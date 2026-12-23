use anthropic::error::RequestError;
use anthropic::types::messages::{MessageCreateParams, MessageParam, StopReason};
use anthropic::{CallError, Client};
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

const SIGN_IN: &str = "Claude needs a sign-in: run `ant auth login`, or set ANTHROPIC_API_KEY";
const MAX_ANSWER: i64 = 16_000;
const MAX_PROGRESS: usize = 16 * 1024 * 1024;
const TOOL_TIME: Duration = Duration::from_secs(60);

pub struct Models {
    pub client: Option<Client>,
    pub tokens_left: u64,
}

impl Models {
    pub fn ask(&mut self, model: &str, prompt: &str, deadline: Instant) -> Result<String, String> {
        let spent = "this run has used up its AI allowance; raise --ai-tokens to allow more";
        let room = self.tokens_left.saturating_sub(prompt.len() as u64 / 4);
        if room == 0 {
            return Err(spent.to_owned());
        }
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|error| error.to_string())?;
        let client = &mut self.client;
        let limit = i64::try_from(room).unwrap_or(MAX_ANSWER).min(MAX_ANSWER);
        let answer = runtime.block_on(async {
            let client = match client {
                Some(client) => client.clone(),
                None => {
                    let found =
                        Client::from_env().map_err(|error| format!("{SIGN_IN} ({error})"))?;
                    client.insert(found).clone()
                }
            };
            let params =
                MessageCreateParams::new(model.to_owned(), [MessageParam::user(prompt)], limit);
            let left = deadline.saturating_duration_since(Instant::now());
            tokio::time::timeout(left, async { client.messages().create(&params).await })
                .await
                .map_err(|_| {
                    "the answer took longer than this run allows; raise --max-seconds".to_owned()
                })?
                .map_err(|error| match error {
                    CallError::Request(RequestError::MissingCredentials { .. }) => {
                        SIGN_IN.to_owned()
                    }
                    other => other.to_string(),
                })
        })?;
        let used = answer.usage.input_tokens.max(0) + answer.usage.output_tokens.max(0);
        self.tokens_left = self
            .tokens_left
            .saturating_sub(u64::try_from(used).unwrap_or(u64::MAX));
        match answer.stop_reason {
            Some(StopReason::Refusal) => Err(format!("{model} declined to answer")),
            Some(StopReason::MaxTokens) => Err(if limit < MAX_ANSWER {
                spent.to_owned()
            } else {
                "the answer was too long and was cut off; ask for something shorter".to_owned()
            }),
            _ => Ok(answer.text().to_string()),
        }
    }
}

#[derive(Clone, Debug)]
pub struct ToolServer {
    pub command: String,
    pub arguments: Vec<String>,
    pub environment: Vec<(String, String)>,
}

#[derive(Default)]
pub struct Tools {
    pub known: HashMap<String, ToolServer>,
    running: HashMap<String, Session>,
}

struct Session {
    child: Child,
    input: ChildStdin,
    lines: Receiver<Value>,
    next: i64,
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Tools {
    pub fn from_file(path: &Path) -> Result<Self, String> {
        let wrong = |error: String| format!("{}: {error}", path.display());
        let text = fs::read_to_string(path).map_err(|error| wrong(error.to_string()))?;
        let config: Value =
            serde_json::from_str(&text).map_err(|error| wrong(error.to_string()))?;
        let servers = config["mcpServers"]
            .as_object()
            .ok_or_else(|| wrong("expected an `mcpServers` object".to_owned()))?;
        let words = |value: &Value| {
            value
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|word| word.as_str().map(str::to_owned))
                .collect()
        };
        let mut known = HashMap::new();
        for (name, server) in servers {
            let command = server["command"].as_str().ok_or_else(|| {
                wrong(format!(
                    "`{name}` has no `command`; only local tool servers work"
                ))
            })?;
            let environment = server["env"]
                .as_object()
                .into_iter()
                .flatten()
                .filter_map(|(key, value)| Some((key.clone(), value.as_str()?.to_owned())))
                .collect();
            known.insert(
                name.clone(),
                ToolServer {
                    command: command.to_owned(),
                    arguments: words(&server["args"]),
                    environment,
                },
            );
        }
        Ok(Self {
            known,
            running: HashMap::new(),
        })
    }

    pub fn call(
        &mut self,
        target: &str,
        input: &Value,
        deadline: Instant,
    ) -> Result<Value, String> {
        let (server, tool) = target
            .split_once('/')
            .ok_or_else(|| format!("write `{target}` as \"server/tool\""))?;
        if !input.is_object() {
            return Err("a tool needs a record or a map as its input".to_owned());
        }
        let deadline = deadline.min(Instant::now() + TOOL_TIME);
        if !self.running.contains_key(server) {
            let known = self.known.get(server).ok_or_else(|| {
                format!("there is no tool server called `{server}`; list it in the --tools file")
            })?;
            let session = Session::start(known, deadline)
                .map_err(|error| format!("`{server}` did not start: {error}"))?;
            self.running.insert(server.to_owned(), session);
        }
        let Some(session) = self.running.get_mut(server) else {
            return Err("the tool server is not running".to_owned());
        };
        let outcome = session.ask(
            "tools/call",
            json!({ "name": tool, "arguments": input }),
            deadline,
        );
        let result = match outcome {
            Ok(result) => result,
            Err(Trouble::Answered(message)) => return Err(message),
            Err(Trouble::Lost(message)) => {
                self.running.remove(server);
                return Err(message);
            }
        };
        let text = result["content"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|part| part["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n");
        if result["isError"] == true {
            return Err(text);
        }
        Ok(match result.get("structuredContent") {
            Some(content) => content.clone(),
            None => Value::String(text),
        })
    }
}

enum Trouble {
    Answered(String),
    Lost(String),
}

impl Session {
    fn start(server: &ToolServer, deadline: Instant) -> Result<Self, String> {
        let mut child = Command::new(&server.command)
            .args(&server.arguments)
            .envs(server.environment.iter().cloned())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| error.to_string())?;
        let (Some(input), Some(output)) = (child.stdin.take(), child.stdout.take()) else {
            return Err("it has no input or output".to_owned());
        };
        let (sender, lines) = channel();
        std::thread::spawn(move || {
            for line in BufReader::new(output).lines().map_while(Result::ok) {
                if let Ok(message) = serde_json::from_str(&line)
                    && sender.send(message).is_err()
                {
                    break;
                }
            }
        });
        let mut session = Self {
            child,
            input,
            lines,
            next: 0,
        };
        let hello = json!({
            "protocolVersion": "2025-06-18",
            "capabilities": {},
            "clientInfo": { "name": "sequin", "version": env!("CARGO_PKG_VERSION") }
        });
        session
            .ask("initialize", hello, deadline)
            .and_then(|_| {
                session.send(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }))
            })
            .map_err(|trouble| match trouble {
                Trouble::Answered(message) | Trouble::Lost(message) => message,
            })?;
        Ok(session)
    }

    fn send(&mut self, message: &Value) -> Result<(), Trouble> {
        writeln!(self.input, "{message}")
            .and_then(|()| self.input.flush())
            .map_err(|_| Trouble::Lost("the tool server stopped".to_owned()))
    }

    fn ask(&mut self, method: &str, params: Value, deadline: Instant) -> Result<Value, Trouble> {
        self.next += 1;
        let id = self.next;
        self.send(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }))?;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let message = self.lines.recv_timeout(left).map_err(|_| {
                Trouble::Lost("the tool server stopped or took too long".to_owned())
            })?;
            if message.get("method").is_some() {
                if let Some(id) = message.get("id") {
                    let reply = if message["method"] == "ping" {
                        json!({ "jsonrpc": "2.0", "id": id, "result": {} })
                    } else {
                        json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": "not supported" } })
                    };
                    self.send(&reply)?;
                }
                continue;
            }
            if message["id"] != id {
                continue;
            }
            if let Some(error) = message.get("error") {
                let reason = error["message"].as_str().unwrap_or("the tool failed");
                return Err(Trouble::Answered(reason.to_owned()));
            }
            return Ok(message["result"].clone());
        }
    }
}

pub struct Progress {
    path: PathBuf,
    entries: Map<String, Value>,
}

impl Progress {
    pub fn open(path: PathBuf) -> Result<Self, String> {
        let entries = match fs::read_to_string(&path) {
            Ok(text) => serde_json::from_str(&text)
                .map_err(|error| format!("{} is not saved progress: {error}", path.display()))?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Map::new(),
            Err(error) => return Err(format!("{}: {error}", path.display())),
        };
        Ok(Self { path, entries })
    }

    pub fn load(&self, key: &str) -> Option<Value> {
        self.entries.get(key).cloned()
    }

    pub fn store(&mut self, key: &str, value: Value) -> Result<(), String> {
        let before = self.entries.insert(key.to_owned(), value);
        let saved = self.write();
        if saved.is_err() {
            match before {
                Some(before) => self.entries.insert(key.to_owned(), before),
                None => self.entries.remove(key),
            };
        }
        saved
    }

    fn write(&self) -> Result<(), String> {
        let text = serde_json::to_string(&self.entries).map_err(|error| error.to_string())?;
        if text.len() > MAX_PROGRESS {
            return Err("saved progress cannot grow past 16 MB".to_owned());
        }
        let mut draft = self.path.clone().into_os_string();
        draft.push(".new");
        File::create(&draft)
            .and_then(|mut file| {
                file.write_all(text.as_bytes())?;
                file.sync_all()
            })
            .and_then(|()| fs::rename(&draft, &self.path))
            .map_err(|error| error.to_string())
    }
}
