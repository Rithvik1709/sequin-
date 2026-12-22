use crate::error::{Error, Result};
use serde_json::{Value, json};
use std::io::{BufRead, Write};
use std::time::Duration;

pub const URL: &str = "SEQUIN_TOOLS_URL";
pub const TOKEN: &str = "SEQUIN_TOOLS_TOKEN";
const VERSIONS: [&str; 3] = ["2025-06-18", "2025-03-26", "2024-11-05"];

fn catalogue() -> Value {
    json!([
        {
            "name": "team",
            "description": "See who is working on what in this repository: every open task, its agent, status, current step, branch and changed files. Also lists the agents you can hand work to.",
            "inputSchema": { "type": "object", "properties": {} },
            "annotations": { "readOnlyHint": true }
        },
        {
            "name": "send_message",
            "description": "Send a short message to the agent on another task in this repository, for example to agree who edits a file. An agent that has finished is started again to read it. Leave out the task to post on the board for any agent.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "task": { "type": "integer", "description": "The task number shown by `team`" },
                    "text": { "type": "string" }
                },
                "required": ["text"]
            }
        },
        {
            "name": "read_messages",
            "description": "Read new messages from other agents. Set wait_seconds to wait for a reply, up to 50 seconds.",
            "inputSchema": {
                "type": "object",
                "properties": { "wait_seconds": { "type": "integer", "minimum": 0, "maximum": 50 } }
            },
            "annotations": { "readOnlyHint": true }
        },
        {
            "name": "pick_up",
            "description": "Take the oldest message posted on the board for any agent. `team` lists what is waiting. Only take one you will deal with: nobody else gets it afterwards.",
            "inputSchema": { "type": "object", "properties": {} }
        },
        {
            "name": "hand_over",
            "description": "Create a new task for another agent. It goes on the board and a person decides when it starts. Give everything the other agent needs to know.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "agent": { "type": "string", "description": "An agent name shown by `team`" },
                    "title": { "type": "string" },
                    "instructions": { "type": "string" }
                },
                "required": ["agent", "title", "instructions"]
            }
        }
    ])
}

struct Host {
    client: ureq::Agent,
    url: String,
    token: String,
}

impl Host {
    fn call(&self, name: &str, arguments: &Value) -> Result<Value> {
        if ![
            "team",
            "send_message",
            "read_messages",
            "pick_up",
            "hand_over",
        ]
        .contains(&name)
        {
            return Err(Error::missing(format!("there is no tool called `{name}`")));
        }
        let mut reply = self
            .client
            .post(format!("{}/{name}", self.url))
            .header("authorization", format!("Bearer {}", self.token))
            .send_json(arguments)
            .map_err(Error::internal)?;
        let failed = !reply.status().is_success();
        let text = reply.body_mut().read_to_string().map_err(Error::internal)?;
        let body = serde_json::from_str(&text).unwrap_or_else(|_| json!({ "error": text }));
        if failed {
            let reason = body["error"].as_str().unwrap_or("the host refused this");
            return Err(Error::invalid(reason));
        }
        Ok(body)
    }

    fn answer(&self, message: &Value) -> Option<Value> {
        let id = message.get("id")?;
        let params = &message["params"];
        let result = match message["method"].as_str()? {
            "initialize" => {
                let asked = params["protocolVersion"].as_str().unwrap_or_default();
                let version = VERSIONS
                    .into_iter()
                    .find(|version| *version == asked)
                    .unwrap_or(VERSIONS[0]);
                json!({
                    "protocolVersion": version,
                    "capabilities": { "tools": {} },
                    "serverInfo": { "name": "sequin", "version": env!("CARGO_PKG_VERSION") }
                })
            }
            "ping" => json!({}),
            "tools/list" => json!({ "tools": catalogue() }),
            "tools/call" => {
                let empty = json!({});
                let arguments = params.get("arguments").unwrap_or(&empty);
                let name = params["name"].as_str().unwrap_or_default();
                let (text, failed) = match self.call(name, arguments) {
                    Ok(value) => (
                        serde_json::to_string_pretty(&value).unwrap_or_default(),
                        false,
                    ),
                    Err(error) => (error.message, true),
                };
                json!({ "content": [{ "type": "text", "text": text }], "isError": failed })
            }
            _ => {
                return Some(json!({
                    "jsonrpc": "2.0", "id": id,
                    "error": { "code": -32601, "message": "not supported" }
                }));
            }
        };
        Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
    }
}

pub fn serve() -> Result<()> {
    let setting = |name: &str| {
        std::env::var(name)
            .map_err(|_| Error::invalid("the host starts this command for its agents"))
    };
    let host = Host {
        client: ureq::Agent::config_builder()
            .http_status_as_error(false)
            .proxy(None)
            .timeout_global(Some(Duration::from_secs(70)))
            .build()
            .into(),
        url: setting(URL)?,
        token: setting(TOKEN)?,
    };
    let mut output = std::io::stdout().lock();
    for line in std::io::stdin().lock().lines() {
        let Ok(message) = serde_json::from_str(&line?) else {
            continue;
        };
        if let Some(reply) = host.answer(&message) {
            writeln!(output, "{reply}")?;
            output.flush()?;
        }
    }
    Ok(())
}
