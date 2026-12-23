use serde_json::{Value, json};
use std::io::{BufRead, Lines, StdinLock, Write};
use std::process::{Command, Stdio};
use std::time::Duration;

type Input<'a> = Lines<StdinLock<'a>>;

fn send(message: Value) {
    let mut output = std::io::stdout().lock();
    writeln!(output, "{message}").expect("the host closed the connection");
    output.flush().expect("the host closed the connection");
}

fn update(update: Value) {
    send(json!({
        "jsonrpc": "2.0", "method": "session/update",
        "params": { "sessionId": "scripted", "update": update }
    }));
}

fn receive(input: &mut Input) -> Option<Value> {
    input
        .next()
        .and_then(Result::ok)
        .and_then(|line| serde_json::from_str(&line).ok())
}

fn ask(input: &mut Input, title: &str) -> Value {
    let details = match title.strip_prefix("Run: ") {
        Some(command) => json!({ "command": command }),
        None => json!({ "body": "first line\nsecond line", "command": title }),
    };
    send(json!({
        "jsonrpc": "2.0", "id": "question-1", "method": "session/request_permission",
        "params": {
            "sessionId": "scripted",
            "toolCall": { "toolCallId": "call-1", "title": title, "rawInput": details },
            "options": [
                { "optionId": "yes", "name": "Allow", "kind": "allow_once" },
                { "optionId": "no", "name": "Deny", "kind": "reject_once" }
            ]
        }
    }));
    loop {
        let message = receive(input).unwrap_or_else(|| std::process::exit(0));
        if message["id"] == "question-1" {
            return message["result"]["outcome"].clone();
        }
    }
}

fn use_tool(server: &Value, name: &str, arguments: &str) -> String {
    let mut command = Command::new(server["command"].as_str().unwrap_or_default());
    for argument in server["args"].as_array().into_iter().flatten() {
        command.arg(argument.as_str().unwrap_or_default());
    }
    for setting in server["env"].as_array().into_iter().flatten() {
        command.env(
            setting["name"].as_str().unwrap_or_default(),
            setting["value"].as_str().unwrap_or_default(),
        );
    }
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("the tool server did not start");
    let arguments: Value = serde_json::from_str(arguments).unwrap_or_default();
    let mut requests = child.stdin.take().expect("no input");
    for request in [
        json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": "2025-06-18" } }),
        json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
        json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }),
        json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": { "name": name, "arguments": arguments } }),
    ] {
        writeln!(requests, "{request}").expect("the tool server stopped");
    }
    drop(requests);
    let output = child
        .wait_with_output()
        .expect("the tool server did not finish");
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .find(|reply| reply["id"] == 3)
        .and_then(|reply| {
            reply["result"]["content"][0]["text"]
                .as_str()
                .map(str::to_owned)
        })
        .unwrap_or_else(|| "no reply".to_owned())
}

fn spend(amount: f64) {
    update(json!({
        "sessionUpdate": "usage_update", "used": 10, "size": 100,
        "cost": { "amount": amount, "currency": "USD" }
    }));
}

fn perform(
    input: &mut Input,
    tools: &Value,
    budget: &Value,
    spent: &mut f64,
    prompt: &str,
) -> &'static str {
    for line in prompt.lines() {
        let Some((word, rest)) = line.split_once(' ') else {
            continue;
        };
        match word {
            "SAY" => update(json!({
                "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": rest }
            })),
            "WRITE" => {
                let (path, text) = rest.split_once(' ').unwrap_or((rest, ""));
                update(json!({
                    "sessionUpdate": "tool_call", "toolCallId": path, "title": format!("Writing {path}")
                }));
                let result = std::fs::write(path, text.replace("\\n", "\n"));
                if let Err(error) = result {
                    update(json!({
                        "sessionUpdate": "agent_message_chunk",
                        "content": { "type": "text", "text": format!("blocked: {error}") }
                    }));
                }
            }
            "ASK" => {
                let outcome = ask(input, rest);
                if outcome["outcome"] == "cancelled" {
                    return "cancelled";
                }
                if outcome["optionId"] != "yes" {
                    return "end_turn";
                }
            }
            "CHECK" => {
                let output = Command::new("sequin").args(["check", rest]).output();
                let text = match output {
                    Ok(output) => String::from_utf8_lossy(&output.stdout).into_owned(),
                    Err(error) => format!("could not run sequin: {error}"),
                };
                update(json!({
                    "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": text }
                }));
            }
            "TOOL" => {
                let (name, arguments) = rest.split_once(' ').unwrap_or((rest, "{}"));
                let text = format!("{name}: {}\n", use_tool(tools, name, arguments));
                update(json!({
                    "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": text }
                }));
            }
            "SPEND" => {
                *spent = rest.parse().unwrap_or_default();
                spend(*spent);
            }
            "BUDGET" => update(json!({
                "sessionUpdate": "agent_message_chunk",
                "content": { "type": "text", "text": format!("{rest} {budget}") }
            })),
            "SLEEP" => std::thread::sleep(Duration::from_secs(rest.parse().unwrap_or(1))),
            "CRASH" => {
                eprintln!("{rest}");
                std::process::exit(1);
            }
            _ => {}
        }
    }
    "end_turn"
}

fn main() {
    let mut input = std::io::stdin().lock().lines();
    let mut mode = "auto".to_owned();
    let mut tools = Value::Null;
    let mut budget = Value::Null;
    let mut spent = 0.02;
    while let Some(message) = receive(&mut input) {
        let result = match message["method"].as_str() {
            Some("initialize") => json!({ "protocolVersion": 1, "agentCapabilities": {} }),
            Some("session/new") => {
                tools = message["params"]["mcpServers"][0].clone();
                budget =
                    message["params"]["_meta"]["claudeCode"]["options"]["maxBudgetUsd"].clone();
                json!({
                    "sessionId": "scripted",
                    "modes": {
                        "currentModeId": "auto",
                        "availableModes": [{ "id": "auto", "name": "Auto" }, { "id": "default", "name": "Ask" }]
                    }
                })
            }
            Some("session/set_mode") => {
                mode = message["params"]["modeId"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned();
                json!({})
            }
            Some("session/prompt") if mode != "default" => {
                eprintln!("started without asking for approval mode");
                std::process::exit(1);
            }
            Some("session/prompt") => {
                let prompt = message["params"]["prompt"][0]["text"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned();
                let reason = perform(&mut input, &tools, &budget, &mut spent, &prompt);
                spend(spent);
                json!({ "stopReason": reason })
            }
            _ => continue,
        };
        send(json!({ "jsonrpc": "2.0", "id": message["id"], "result": result }));
    }
}
