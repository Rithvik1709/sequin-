use crate::app::{Shared, sync};
use crate::error::{Error, Result};
use crate::sandbox::agent_command;
use crate::store::{DAY, Limits, Owner, Task};
use crate::{team, tools};
use nix::sys::signal::{Signal, killpg};
use nix::unistd::Pid;
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, Command};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::task::JoinHandle;
use tokio::time::{Instant, timeout};

const LANGUAGE_GUIDE: &str = include_str!("../../docs/language.md");
const START_TIME: Duration = Duration::from_secs(180);
const STOP_TIME: Duration = Duration::from_secs(5);
const LAST_WORDS_TIME: Duration = Duration::from_secs(2);
const GIT_TIME: Duration = Duration::from_secs(300);
const MAX_DETAIL: usize = 8000;
const MAX_LINE: usize = 32 * 1024 * 1024;
const ASKING_MODE: &str = "default";
const NOTHING_TO_PUSH: i32 = 10;

const PREPARE: &str = r#"
if [ -d .git ]; then
    git remote set-url origin "$SEQUIN_URL"
else
    git clone --quiet "$SEQUIN_URL" . && git checkout --quiet -b "$SEQUIN_BRANCH"
fi &&
git config user.name "$SEQUIN_AGENT" &&
git config user.email "$SEQUIN_AGENT@sequin.local"
"#;

const FINISH: &str = r#"
git add --all &&
{ git diff --cached --quiet || git commit --quiet --message "$SEQUIN_TITLE"; } &&
git fetch --quiet origin &&
if [ "$(git rev-list --count origin/main..HEAD)" -eq 0 ]; then exit 10; fi &&
git push --quiet origin "HEAD:refs/heads/$SEQUIN_BRANCH"
"#;

pub struct Run {
    pub commands: UnboundedSender<Order>,
    pub questions: Vec<Question>,
}

pub enum Order {
    Answer { question: String, option: String },
    Message(String),
    Stop,
}

#[derive(Clone, Debug, Serialize)]
pub struct Question {
    pub id: String,
    pub title: String,
    pub details: Vec<Detail>,
    pub options: Vec<Choice>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Detail {
    pub name: String,
    pub text: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct Choice {
    pub id: String,
    pub name: String,
    pub kind: String,
}

enum End {
    Finished,
    Stopped,
    Limited { note: String, unread: Vec<String> },
}

struct Outcome {
    status: &'static str,
    note: String,
    pending: String,
}

impl Outcome {
    fn new(status: &'static str, note: impl Into<String>) -> Self {
        Self {
            status,
            note: note.into(),
            pending: String::new(),
        }
    }
}

struct Clock {
    used: Duration,
    allowed: Duration,
    since: Option<Instant>,
}

impl Clock {
    fn new(used_minutes: f64, limits: Limits) -> Self {
        Self {
            used: Duration::from_secs_f64(used_minutes * 60.0),
            allowed: Duration::from_secs_f64(limits.minutes * 60.0),
            since: Some(Instant::now()),
        }
    }

    fn pause(&mut self) {
        if let Some(since) = self.since.take() {
            self.used += since.elapsed();
        }
    }

    fn resume(&mut self) {
        self.since.get_or_insert_with(Instant::now);
    }

    fn runs_out(&self) -> Option<Instant> {
        self.since
            .map(|since| since + self.allowed.saturating_sub(self.used))
    }
}

pub fn start(app: &Shared, id: i64, message: Option<String>) -> Result<()> {
    let task = app.store.task(id)?;
    let command = app
        .store
        .agents()?
        .into_iter()
        .find(|agent| agent.name == task.agent)
        .map(|agent| agent.command)
        .ok_or_else(|| Error::missing("this agent no longer exists"))?;
    let has_main = app
        .repo(&task.repo)?
        .branches()?
        .iter()
        .any(|(branch, _)| branch == "main");
    if !has_main {
        return Err(Error::conflict(
            "push a main branch to this repository before starting an agent",
        ));
    }
    if !app.store.begin_task(id)? {
        return Err(Error::conflict("this task is already running"));
    }
    let (commands, orders) = unbounded_channel();
    app.runs().insert(
        id,
        Run {
            commands,
            questions: Vec::new(),
        },
    );
    let app = Arc::clone(app);
    tokio::spawn(async move {
        let outcome = work(&app, &task, &command, message, orders).await;
        app.runs().remove(&id);
        let Outcome {
            status,
            note,
            pending,
        } = outcome.unwrap_or_else(|error| Outcome::new("failed", error.message));
        let _ = app.store.revoke_task_tokens(id);
        let _ = app
            .store
            .add_event(id, "status", &format!("{status} {note}"));
        if let Err(error) = app.store.end_task(id, status, &note, &pending) {
            eprintln!("could not record the end of task {id}: {}", error.message);
        }
        if status == "done" && app.store.has_unread(id).unwrap_or_default() {
            let _ = team::wake(&app, id);
        }
    });
    Ok(())
}

async fn work(
    app: &Shared,
    task: &Task,
    command: &[String],
    message: Option<String>,
    orders: UnboundedReceiver<Order>,
) -> Result<Outcome> {
    let folder = app.data.join("work").join(task.id.to_string());
    std::fs::create_dir_all(&folder)?;
    let token = app.store.issue_token(Owner::Task(task.id), DAY)?;
    let tools = json!([{
        "name": "sequin",
        "command": std::env::current_exe()?.to_string_lossy(),
        "args": ["tools"],
        "env": [
            { "name": tools::URL, "value": format!("http://127.0.0.1:{}/agent", app.port) },
            { "name": tools::TOKEN, "value": token }
        ]
    }]);
    let workspace = Workspace {
        app,
        task,
        folder,
        tools,
        url: format!(
            "http://sequin:{token}@127.0.0.1:{}/git/{}.git",
            app.port, task.repo
        ),
    };
    app.store.set_step(task.id, "Copying the repository")?;
    workspace.script(PREPARE).await?;
    let mut session = Session::open(&workspace, command, orders).await?;
    let mail = app.store.unread(task.id)?;
    let extra: Vec<String> = [Some(task.pending.clone()), message]
        .into_iter()
        .flatten()
        .filter(|text| !text.is_empty())
        .collect();
    let letter = (!mail.is_empty()).then(|| team::letter(&mail));
    let prompt = first_prompt(&workspace, &extra.join("\n\n"), letter.as_deref());
    let outcome = session.converse(prompt).await;
    session.clock.pause();
    app.store
        .set_used_minutes(task.id, session.clock.used.as_secs_f64() / 60.0)?;
    session.close().await;
    match outcome? {
        End::Finished => {}
        End::Stopped => {
            return Ok(Outcome::new(
                "stopped",
                "You stopped this agent. Its work so far is kept.",
            ));
        }
        End::Limited { note, unread } => {
            let pending: Vec<_> = extra.into_iter().chain(letter).chain(unread).collect();
            return Ok(Outcome {
                status: "limit",
                note: format!(
                    "{note} Its work so far is kept. Continue to give it the same allowance again."
                ),
                pending: pending.join("\n\n"),
            });
        }
    }
    app.store.set_step(task.id, "Pushing the change")?;
    if workspace.script(FINISH).await? == NOTHING_TO_PUSH {
        let next = app
            .store
            .handovers()?
            .into_iter()
            .filter(|(_, from, _)| *from == task.id)
            .map(|(next, _, _)| next)
            .max();
        if let Some(next) = next {
            return Ok(Outcome::new(
                "handed_over",
                format!("Handed over to task {next}."),
            ));
        }
        return Ok(Outcome::new(
            "failed",
            "The agent finished without changing any files.",
        ));
    }
    app.store.set_step(task.id, "Checking the change")?;
    sync(app, &task.repo).await?;
    Ok(Outcome::new("done", ""))
}

fn first_prompt(workspace: &Workspace, extra: &str, letter: Option<&str>) -> String {
    let task = workspace.task;
    let mut prompt = format!(
        "{}\n\n{}\n\nWork only inside this folder. Do not push; your work is committed and pushed for you when you finish.",
        task.title, task.prompt
    );
    if task.status == "limit" {
        prompt.push_str("\n\nYou worked on this task before and were stopped partway at a time or cost limit. This folder holds that work. Look at what is already done, then finish the rest.");
    }
    if !extra.is_empty() {
        prompt.push_str(&format!(
            "\n\nThis folder already holds earlier work on this task. New instructions:\n{extra}"
        ));
    }
    prompt.push_str("\n\nOther agents may be working in this repository. Use the `sequin` tools when it helps: `team` shows who is working on what, `send_message` and `read_messages` let you coordinate, `pick_up` takes a message posted for any agent, and `hand_over` creates a task for another agent. If you expect to edit something others may also be editing, check `team` first.");
    if let Some(letter) = letter {
        prompt.push_str("\n\n");
        prompt.push_str(letter);
    }
    let mentions = format!("{} {}", task.title, task.prompt).to_lowercase();
    let uses_sequin = mentions.contains("sequin")
        || std::fs::read_dir(&workspace.folder).is_ok_and(|entries| {
            entries
                .flatten()
                .any(|entry| entry.path().extension().is_some_and(|kind| kind == "sqn"))
        });
    if uses_sequin {
        prompt.push_str("\n\nSequin files end in .sqn. The `sequin` command is installed: before you finish, run `sequin check FILE` and `sequin test FILE` on each one you changed and fix what they report. This is the whole language:\n\n");
        prompt.push_str(LANGUAGE_GUIDE);
    }
    prompt
}

struct Workspace<'a> {
    app: &'a Shared,
    task: &'a Task,
    folder: PathBuf,
    tools: Value,
    url: String,
}

impl Workspace<'_> {
    fn command(&self, program: &[String]) -> Command {
        let mut command = agent_command(
            self.app.agent_sandbox.as_ref(),
            &self.app.data,
            &self.folder,
            program,
        );
        command.kill_on_drop(true);
        command
    }

    async fn script(&self, script: &str) -> Result<i32> {
        let program = ["/bin/sh", "-c", script].map(str::to_owned);
        let output = self
            .command(&program)
            .env("SEQUIN_URL", &self.url)
            .env("SEQUIN_BRANCH", self.task.branch())
            .env("SEQUIN_AGENT", &self.task.agent)
            .env("SEQUIN_TITLE", &self.task.title)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_TERMINAL_PROMPT", "0")
            .stdin(Stdio::null())
            .output();
        let output = timeout(GIT_TIME, output)
            .await
            .map_err(|_| Error::internal("git took longer than 5 minutes"))??;
        match output.status.code() {
            Some(code @ (0 | NOTHING_TO_PUSH)) => Ok(code),
            _ => {
                let detail = String::from_utf8_lossy(&output.stderr).replace(&self.url, "the host");
                Err(Error::internal(format!("git failed: {}", detail.trim())))
            }
        }
    }
}

struct Session<'a> {
    app: &'a Shared,
    task: i64,
    folder: PathBuf,
    child: Child,
    tools: Value,
    input: ChildStdin,
    lines: UnboundedReceiver<Value>,
    orders: UnboundedReceiver<Order>,
    errors: Arc<std::sync::Mutex<VecDeque<String>>>,
    error_reader: JoinHandle<()>,
    waiting: Vec<(String, Value)>,
    queued: VecDeque<String>,
    speech: String,
    session: Option<String>,
    next_id: i64,
    stop_at: Option<Instant>,
    clock: Clock,
    limits: Limits,
    cost_before: f64,
    used_before: f64,
    session_cost: f64,
    limit: Option<String>,
}

impl<'a> Session<'a> {
    async fn open(
        workspace: &Workspace<'a>,
        command: &[String],
        orders: UnboundedReceiver<Order>,
    ) -> Result<Self> {
        let mut child = workspace
            .command(command)
            .process_group(0)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| {
                Error::internal(format!("could not start `{}`: {error}", command.join(" ")))
            })?;
        let (Some(input), Some(output), Some(stderr)) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take())
        else {
            return Err(Error::internal("the agent has no input or output"));
        };
        let (sender, lines) = unbounded_channel();
        tokio::spawn(async move {
            let mut reader = BufReader::new(output);
            let mut line = Vec::new();
            while read_line(&mut reader, &mut line).await {
                if let Ok(message) = serde_json::from_slice(&line)
                    && sender.send(message).is_err()
                {
                    break;
                }
            }
        });
        let errors: Arc<std::sync::Mutex<VecDeque<String>>> = Arc::default();
        let kept = Arc::clone(&errors);
        let error_reader = tokio::spawn(async move {
            let mut reader = BufReader::new(stderr);
            let mut line = Vec::new();
            while read_line(&mut reader, &mut line).await {
                if let Ok(mut kept) = kept.lock() {
                    kept.push_back(shorten(String::from_utf8_lossy(&line).trim(), 500));
                    if kept.len() > 5 {
                        kept.pop_front();
                    }
                }
            }
        });
        let limits = workspace.app.limits(workspace.task);
        Ok(Self {
            app: workspace.app,
            task: workspace.task.id,
            folder: workspace.folder.clone(),
            tools: workspace.tools.clone(),
            child,
            input,
            lines,
            orders,
            errors,
            error_reader,
            waiting: Vec::new(),
            queued: VecDeque::new(),
            speech: String::new(),
            session: None,
            next_id: 0,
            stop_at: None,
            clock: Clock::new(workspace.task.used_minutes, limits),
            limits,
            cost_before: workspace.task.cost.unwrap_or_default(),
            used_before: workspace.task.used_cost,
            session_cost: 0.0,
            limit: None,
        })
    }

    async fn converse(&mut self, prompt: String) -> Result<End> {
        self.app.store.set_step(self.task, "Starting the agent")?;
        let begin = async {
            self.call(
                "initialize",
                json!({
                    "protocolVersion": 1,
                    "clientCapabilities": {},
                    "clientInfo": { "name": "sequin-host", "title": "Sequin Host", "version": env!("CARGO_PKG_VERSION") }
                }),
            )
            .await?;
            let folder = self.folder.to_string_lossy().into_owned();
            let tools = self.tools.clone();
            let budget = self.limits.cost - self.used_before;
            self.call(
                "session/new",
                json!({
                    "cwd": folder,
                    "mcpServers": tools,
                    "_meta": { "claudeCode": { "options": { "maxBudgetUsd": budget } } }
                }),
            )
            .await
        };
        let opened = timeout(START_TIME, begin)
            .await
            .map_err(|_| Error::internal("the agent did not start within 3 minutes"))?;
        if self.stop_at.is_some() {
            return self.cut_short(false, None).await;
        }
        let opened = opened?;
        let session = opened["sessionId"]
            .as_str()
            .ok_or_else(|| Error::internal("the agent did not open a session"))?
            .to_owned();
        self.session = Some(session.clone());
        self.ask_before_acting(&session, &opened["modes"]).await?;
        self.queued.push_front(prompt);
        let mut follow_up = false;
        while let Some(text) = self.queued.pop_front() {
            self.app.store.set_step(self.task, "Thinking")?;
            let result = self
                .call(
                    "session/prompt",
                    json!({ "sessionId": session, "prompt": [{ "type": "text", "text": text }] }),
                )
                .await;
            self.flush_speech()?;
            if self.stop_at.is_some() {
                let finished = result.is_ok_and(|result| result["stopReason"] == "end_turn");
                return self.cut_short(finished, follow_up.then_some(text)).await;
            }
            match result?["stopReason"].as_str() {
                Some("end_turn") => {}
                Some("cancelled") => return Ok(End::Stopped),
                Some("refusal") => return Err(Error::internal("the agent refused this task")),
                other => {
                    return Err(Error::internal(format!(
                        "the agent ran out of room before finishing ({})",
                        other.unwrap_or("unknown reason")
                    )));
                }
            }
            follow_up = true;
            while let Ok(order) = self.orders.try_recv() {
                self.obey(order).await?;
            }
            if self.queued.is_empty() {
                let mail = self.app.store.unread(self.task)?;
                if !mail.is_empty() {
                    self.queued.push_back(team::letter(&mail));
                } else if let Some(post) = self.app.store.pick_up(self.task, None)? {
                    self.queued.push_back(team::notice(&post));
                }
            }
        }
        Ok(End::Finished)
    }

    async fn cut_short(&mut self, finished: bool, current: Option<String>) -> Result<End> {
        let Some(note) = self.limit.take() else {
            return Ok(End::Stopped);
        };
        while let Ok(order) = self.orders.try_recv() {
            self.obey(order).await?;
        }
        if finished && self.queued.is_empty() {
            return Ok(End::Finished);
        }
        Ok(End::Limited {
            note,
            unread: current
                .filter(|_| !finished)
                .into_iter()
                .chain(self.queued.drain(..))
                .collect(),
        })
    }

    async fn halt(&mut self, note: String) -> Result<()> {
        if self.stop_at.is_none() {
            self.limit = Some(note);
            self.obey(Order::Stop).await?;
        }
        Ok(())
    }

    async fn ask_before_acting(&mut self, session: &str, modes: &Value) -> Result<()> {
        let offered = modes["availableModes"]
            .as_array()
            .is_some_and(|modes| modes.iter().any(|mode| mode["id"] == ASKING_MODE));
        if offered && modes["currentModeId"] != ASKING_MODE {
            self.call(
                "session/set_mode",
                json!({ "sessionId": session, "modeId": ASKING_MODE }),
            )
            .await?;
        }
        Ok(())
    }

    async fn send(&mut self, message: Value) -> Result<()> {
        let line = format!("{message}\n");
        match self.input.write_all(line.as_bytes()).await {
            Ok(()) => Ok(()),
            Err(_) => Err(self.lost().await),
        }
    }

    async fn lost(&mut self) -> Error {
        if !self.error_reader.is_finished() {
            let _ = timeout(LAST_WORDS_TIME, &mut self.error_reader).await;
        }
        let detail = self
            .errors
            .lock()
            .map(|lines| lines.iter().cloned().collect::<Vec<_>>().join("\n"))
            .unwrap_or_default();
        Error::internal(format!("the agent stopped unexpectedly. {detail}").trim())
    }

    async fn call(&mut self, method: &str, params: Value) -> Result<Value> {
        self.next_id += 1;
        let id = self.next_id;
        self.send(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }))
            .await?;
        loop {
            let stop_at = self.stop_at;
            let runs_out = self.clock.runs_out();
            tokio::select! {
                message = self.lines.recv() => {
                    let Some(message) = message else {
                        return Err(self.lost().await);
                    };
                    if message.get("method").is_some() {
                        self.hear(message).await?;
                    } else if message["id"] == id {
                        if let Some(error) = message.get("error") {
                            let reason = error["message"].as_str().unwrap_or("unknown error");
                            return Err(Error::internal(format!("the agent reported: {reason}")));
                        }
                        return Ok(message["result"].clone());
                    }
                }
                order = self.orders.recv() => {
                    if let Some(order) = order {
                        self.obey(order).await?;
                        if self.stop_at.is_some() && self.session.is_none() {
                            return Err(Error::internal("stopped"));
                        }
                    }
                }
                () = async { tokio::time::sleep_until(runs_out.unwrap_or_else(Instant::now)).await }, if runs_out.is_some() && stop_at.is_none() => {
                    self.halt(format!("Stopped after {} minutes of work, its limit.", self.limits.minutes)).await?;
                    if self.session.is_none() {
                        return Err(Error::internal("stopped"));
                    }
                }
                () = async { tokio::time::sleep_until(stop_at.unwrap_or_else(Instant::now)).await }, if stop_at.is_some() => {
                    return Err(Error::internal("stopped"));
                }
            }
        }
    }

    async fn hear(&mut self, message: Value) -> Result<()> {
        let id = message.get("id").cloned();
        match (message["method"].as_str(), id) {
            (Some("session/update"), None) => {
                self.update(&message["params"]["update"])?;
                let used = self.used_before + self.session_cost;
                if used >= self.limits.cost {
                    self.halt(format!(
                        "Stopped after spending {used:.2}. Its limit is {:.2}.",
                        self.limits.cost
                    ))
                    .await?;
                }
                Ok(())
            }
            (Some("session/request_permission"), Some(id)) => {
                self.ask(id, &message["params"]).await
            }
            (_, Some(id)) => {
                self.send(json!({
                    "jsonrpc": "2.0", "id": id,
                    "error": { "code": -32601, "message": "not supported" }
                }))
                .await
            }
            _ => Ok(()),
        }
    }

    fn update(&mut self, update: &Value) -> Result<()> {
        let kind = update["sessionUpdate"].as_str().unwrap_or_default();
        if kind == "agent_message_chunk" {
            self.speech
                .push_str(update["content"]["text"].as_str().unwrap_or_default());
            if self.speech.len() > 20_000 {
                self.flush_speech()?;
            }
            return Ok(());
        }
        let store = &self.app.store;
        match kind {
            "tool_call" => {
                let title = shorten(update["title"].as_str().unwrap_or("Working"), 200);
                self.flush_speech()?;
                store.add_event(self.task, "tool", &title)?;
                store.set_step(self.task, &title)?;
            }
            "plan" => {
                let current = update["entries"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find(|entry| entry["status"] == "in_progress")
                    .and_then(|entry| entry["content"].as_str());
                if let Some(current) = current {
                    store.set_step(self.task, &shorten(current, 200))?;
                }
            }
            "usage_update" => {
                if let (Some(amount), Some(currency)) = (
                    update["cost"]["amount"].as_f64(),
                    update["cost"]["currency"].as_str(),
                ) {
                    self.session_cost = self.session_cost.max(amount);
                    store.set_cost(
                        self.task,
                        self.cost_before + self.session_cost,
                        self.used_before + self.session_cost,
                        &shorten(currency, 10),
                    )?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn flush_speech(&mut self) -> Result<()> {
        let speech = std::mem::take(&mut self.speech);
        if speech.trim().is_empty() {
            return Ok(());
        }
        self.app.store.add_event(self.task, "agent", speech.trim())
    }

    async fn ask(&mut self, id: Value, params: &Value) -> Result<()> {
        self.flush_speech()?;
        if self.stop_at.is_some() {
            return self.reply(id, json!({ "outcome": "cancelled" })).await;
        }
        let call = &params["toolCall"];
        let options = params["options"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|option| {
                Some(Choice {
                    id: option["optionId"].as_str()?.to_owned(),
                    name: shorten(option["name"].as_str().unwrap_or("Choose"), 80),
                    kind: option["kind"].as_str().unwrap_or_default().to_owned(),
                })
            })
            .collect();
        let question = Question {
            id: id.to_string(),
            title: shorten(
                call["title"]
                    .as_str()
                    .unwrap_or("The agent needs permission"),
                400,
            ),
            details: details(&call["rawInput"])?,
            options,
        };
        self.app
            .store
            .add_event(self.task, "question", &question.title)?;
        self.waiting.push((question.id.clone(), id));
        self.clock.pause();
        if let Some(run) = self.app.runs().get_mut(&self.task) {
            run.questions.push(question);
        }
        Ok(())
    }

    async fn reply(&mut self, id: Value, outcome: Value) -> Result<()> {
        self.send(json!({ "jsonrpc": "2.0", "id": id, "result": { "outcome": outcome } }))
            .await
    }

    async fn obey(&mut self, order: Order) -> Result<()> {
        match order {
            Order::Message(text) => {
                self.app.store.add_event(self.task, "you", &text)?;
                self.queued.push_back(text);
                Ok(())
            }
            Order::Answer { question, option } => {
                let Some(index) = self.waiting.iter().position(|(id, _)| *id == question) else {
                    return Ok(());
                };
                let (_, id) = self.waiting.remove(index);
                if self.waiting.is_empty() {
                    self.clock.resume();
                }
                let asked = self.app.runs().get_mut(&self.task).and_then(|run| {
                    let index = run
                        .questions
                        .iter()
                        .position(|asked| asked.id == question)?;
                    Some(run.questions.remove(index))
                });
                let name = asked
                    .and_then(|asked| asked.options.into_iter().find(|choice| choice.id == option))
                    .map(|choice| choice.name);
                self.app
                    .store
                    .add_event(self.task, "you", &name.unwrap_or_default())?;
                self.reply(id, json!({ "outcome": "selected", "optionId": option }))
                    .await
            }
            Order::Stop => {
                if self.stop_at.is_some() {
                    return Ok(());
                }
                self.stop_at = Some(Instant::now() + STOP_TIME);
                if let Some(run) = self.app.runs().get_mut(&self.task) {
                    run.questions.clear();
                }
                if let Some(session) = self.session.clone() {
                    self.send(json!({
                        "jsonrpc": "2.0", "method": "session/cancel", "params": { "sessionId": session }
                    }))
                    .await?;
                }
                for (_, id) in std::mem::take(&mut self.waiting) {
                    self.reply(id, json!({ "outcome": "cancelled" })).await?;
                }
                Ok(())
            }
        }
    }

    async fn close(mut self) {
        let group = self
            .child
            .id()
            .and_then(|id| i32::try_from(id).ok())
            .map(Pid::from_raw);
        drop(self.input);
        let finished = timeout(Duration::from_secs(2), self.child.wait())
            .await
            .is_ok();
        if let Some(group) = group {
            let _ = killpg(group, Signal::SIGTERM);
            if !finished {
                let _ = timeout(Duration::from_secs(2), self.child.wait()).await;
            }
            let _ = killpg(group, Signal::SIGKILL);
        }
    }
}

async fn read_line(
    reader: &mut (impl tokio::io::AsyncBufRead + Unpin),
    line: &mut Vec<u8>,
) -> bool {
    use tokio::io::AsyncReadExt;
    line.clear();
    match reader.take(MAX_LINE as u64).read_until(b'\n', line).await {
        Ok(0) | Err(_) => false,
        Ok(size) => size < MAX_LINE,
    }
}

fn details(input: &Value) -> Result<Vec<Detail>> {
    let readable = |value: &Value| match value {
        Value::String(text) => Ok(shorten(text, MAX_DETAIL)),
        other => Ok::<_, Error>(shorten(&serde_json::to_string_pretty(other)?, MAX_DETAIL)),
    };
    let mut details = match input {
        Value::Null => Vec::new(),
        Value::Object(fields) => fields
            .iter()
            .map(|(name, value)| {
                Ok(Detail {
                    name: shorten(name, 80),
                    text: readable(value)?,
                })
            })
            .collect::<Result<_>>()?,
        other => vec![Detail {
            name: "Request".to_owned(),
            text: readable(other)?,
        }],
    };
    details.sort_by_key(|detail| detail.text.contains('\n'));
    Ok(details)
}

fn shorten(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        return text.to_owned();
    }
    let kept: String = text.chars().take(limit).collect();
    format!("{kept}… [{} more characters]", text.chars().count() - limit)
}
