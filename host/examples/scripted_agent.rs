use serde_json::{Value, json};
use std::io::{BufRead, Lines, StdinLock, Write};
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
    send(json!({
        "jsonrpc": "2.0", "id": "question-1", "method": "session/request_permission",
        "params": {
            "sessionId": "scripted",
            "toolCall": { "toolCallId": "call-1", "title": title, "rawInput": { "body": "first line\nsecond line", "command": title } },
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

fn perform(input: &mut Input, prompt: &str) -> &'static str {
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
                let output = std::process::Command::new("sequin")
                    .args(["check", rest])
                    .output();
                let text = match output {
                    Ok(output) => String::from_utf8_lossy(&output.stdout).into_owned(),
                    Err(error) => format!("could not run sequin: {error}"),
                };
                update(json!({
                    "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": text }
                }));
            }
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
    while let Some(message) = receive(&mut input) {
        let result = match message["method"].as_str() {
            Some("initialize") => json!({ "protocolVersion": 1, "agentCapabilities": {} }),
            Some("session/new") => json!({
                "sessionId": "scripted",
                "modes": {
                    "currentModeId": "auto",
                    "availableModes": [{ "id": "auto", "name": "Auto" }, { "id": "default", "name": "Ask" }]
                }
            }),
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
                let reason = perform(&mut input, &prompt);
                update(json!({
                    "sessionUpdate": "usage_update", "used": 10, "size": 100,
                    "cost": { "amount": 0.02, "currency": "USD" }
                }));
                json!({ "stopReason": reason })
            }
            _ => continue,
        };
        send(json!({ "jsonrpc": "2.0", "id": message["id"], "result": result }));
    }
}
