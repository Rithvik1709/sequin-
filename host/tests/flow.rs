use serde_json::{Value, json};
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};
use tempfile::TempDir;

struct Host {
    process: Child,
    address: String,
    token: String,
    cookie: String,
    folder: TempDir,
}

impl Drop for Host {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

fn target() -> PathBuf {
    Path::new(env!("CARGO_BIN_EXE_sequin-host"))
        .parent()
        .unwrap()
        .to_owned()
}

fn git(folder: &Path, arguments: &[&str]) -> Output {
    Command::new("git")
        .current_dir(folder)
        .args(["-c", "user.name=ada", "-c", "user.email=ada@example.com"])
        .args(arguments)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .unwrap()
}

fn succeed(folder: &Path, arguments: &[&str]) {
    let output = git(folder, arguments);
    assert!(
        output.status.success(),
        "git {arguments:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn client() -> ureq::Agent {
    ureq::Agent::config_builder()
        .http_status_as_error(false)
        .build()
        .into()
}

impl Host {
    fn start(limit: &str) -> Self {
        assert!(
            target().join("sequin").exists(),
            "run the tests for the whole workspace so that `sequin` is built"
        );
        let folder = tempfile::tempdir().unwrap();
        let data = folder.path().join("data");
        let person = Command::new(env!("CARGO_BIN_EXE_sequin-host"))
            .arg("--data")
            .arg(&data)
            .args(["person", "ada"])
            .output()
            .unwrap();
        let token = String::from_utf8(person.stdout)
            .unwrap()
            .lines()
            .last()
            .unwrap()
            .to_owned();
        let mut process = Command::new(env!("CARGO_BIN_EXE_sequin-host"))
            .arg("--data")
            .arg(&data)
            .args(["serve", "--port", "0", "--review-limit", limit])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut line = String::new();
        BufReader::new(process.stdout.take().unwrap())
            .read_line(&mut line)
            .unwrap();
        let address = line.split_whitespace().last().unwrap().to_owned();
        let mut host = Self {
            process,
            address,
            token,
            cookie: String::new(),
            folder,
        };
        let reply = client()
            .post(format!("{}/api/login", host.address))
            .header("x-sequin", "1")
            .send_json(json!({ "token": host.token }))
            .unwrap();
        host.cookie = reply.headers()["set-cookie"]
            .to_str()
            .unwrap()
            .split(';')
            .next()
            .unwrap()
            .to_owned();
        let agent = target().join("examples/scripted_agent");
        host.post("/api/repos", json!({ "name": "app" }));
        host.post(
            "/api/agents",
            json!({ "name": "scripted", "command": [agent] }),
        );
        host
    }

    fn try_post(&self, path: &str, body: Value) -> (u16, Value) {
        let mut reply = client()
            .post(format!("{}{path}", self.address))
            .header("cookie", &self.cookie)
            .header("x-sequin", "1")
            .send_json(body)
            .unwrap();
        let status = reply.status().as_u16();
        (status, reply.body_mut().read_json().unwrap())
    }

    fn post(&self, path: &str, body: Value) -> Value {
        let (status, reply) = self.try_post(path, body);
        assert_eq!(status, 200, "{path}: {reply}");
        reply
    }

    fn get(&self, path: &str) -> Value {
        client()
            .get(format!("{}{path}", self.address))
            .header("cookie", &self.cookie)
            .call()
            .unwrap()
            .body_mut()
            .read_json()
            .unwrap()
    }

    fn remote(&self, token: &str) -> String {
        let host = self.address.strip_prefix("http://").unwrap();
        format!("http://sequin:{token}@{host}/git/app.git")
    }

    fn seed(&self) -> PathBuf {
        let work = self.folder.path().join("ada");
        fs::create_dir(&work).unwrap();
        succeed(&work, &["init", "--quiet", "--initial-branch=main"]);
        fs::write(work.join("job.sqn"), "fn main() {\n    print(\"hi\")\n}\n").unwrap();
        succeed(&work, &["add", "."]);
        succeed(&work, &["commit", "--quiet", "-m", "start"]);
        succeed(
            &work,
            &["remote", "add", "origin", &self.remote(&self.token)],
        );
        succeed(&work, &["push", "--quiet", "origin", "main"]);
        work
    }

    fn task(&self, prompt: &str) -> i64 {
        let reply = self.post(
            "/api/tasks",
            json!({ "repo": "app", "agent": "scripted", "title": "A task", "prompt": prompt }),
        );
        let id = reply["id"].as_i64().unwrap();
        self.post(&format!("/api/tasks/{id}/start"), json!({}));
        id
    }

    fn wait_for(&self, wanted: impl Fn(&Value) -> bool) {
        let limit = Instant::now() + Duration::from_secs(20);
        while Instant::now() < limit {
            let board = self.get("/api/board");
            if board["cards"].as_array().unwrap().iter().any(&wanted) {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        panic!("the expected card never appeared");
    }

    fn wait(&self, key: &str, ready: impl Fn(&Value) -> bool) -> Value {
        let limit = Instant::now() + Duration::from_secs(20);
        let mut last = Value::Null;
        while Instant::now() < limit {
            let board = self.get("/api/board");
            let card = board["cards"]
                .as_array()
                .unwrap()
                .iter()
                .find(|card| card["key"] == key);
            if let Some(card) = card {
                if ready(card) {
                    return card.clone();
                }
                last = card.clone();
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        panic!("{key} never became ready: {last:#}");
    }
}

fn in_column(column: &str) -> impl Fn(&Value) -> bool + '_ {
    move |card| card["column"] == column
}

#[test]
fn an_agent_change_with_new_access_waits_for_a_person() {
    let host = Host::start("5");
    let work = host.seed();
    let quiet = host.task("WRITE quiet.sqn fn two() -> Int {\\n    2\\n}\\n\\ntest \"two\" {\\n    expect two() == 2\\n}\\n");
    let risky = host.task("SAY Starting\nASK Run a command\nWRITE job.sqn fn main() -> Result<Unit, Text> uses http.get(\"example.com\") {\\n    print(http.get(\"https://example.com\")?)\\n    Ok(())\\n}\\n");
    let (quiet_key, risky_key) = (format!("task-{quiet}"), format!("task-{risky}"));

    let asking = host.wait(&risky_key, |card| card["questions"][0].is_object());
    assert_eq!(asking["column"], "needs_you");
    let question = &asking["questions"][0];
    assert_eq!(
        question["details"],
        json!([
            { "name": "command", "text": "Run a command" },
            { "name": "body", "text": "first line\nsecond line" }
        ])
    );
    let answer = |option: &str| json!({ "question": question["id"], "option": option });
    let path = format!("/api/tasks/{risky}/answer");
    assert_eq!(host.try_post(&path, answer("always")).0, 409);
    host.post(&path, answer("yes"));

    let ready = host.wait(&quiet_key, in_column("review"));
    assert_eq!(
        ready["change"]["report"]["tests"]["state"], "passed",
        "{ready:#}"
    );
    assert_eq!(ready["task"]["cost"], 0.02);

    let blocked = host.wait(&risky_key, |card| card["change"].is_object());
    assert_eq!(blocked["column"], "needs_you");
    let change = &blocked["change"];
    let gained = &change["report"]["files"][0]["gained"][0];
    assert_eq!(gained["meaning"], "send GET requests to example.com");
    let merge = format!("/api/changes/{}/merge", change["id"]);
    let head = json!({ "head": change["head"] });
    assert_eq!(host.try_post(&merge, head.clone()).0, 409);
    let approve = format!("/api/changes/{}/approve", change["id"]);
    assert_eq!(
        host.try_post(&approve, json!({ "fingerprint": "old" })).0,
        409
    );

    let first = &ready["change"];
    host.post(
        &format!("/api/changes/{}/merge", first["id"]),
        json!({ "head": first["head"] }),
    );
    host.wait(&quiet_key, in_column("merged"));

    host.post(
        &approve,
        json!({ "fingerprint": change["report"]["fingerprint"] }),
    );
    host.wait(&risky_key, in_column("review"));

    let branch = format!("agents/scripted/task-{risky}");
    succeed(&work, &["fetch", "--quiet"]);
    succeed(&work, &["checkout", "--quiet", &branch]);
    fs::write(
        work.join("job.sqn"),
        "fn main() uses fs.delete(\"/\") {\n    let _ = fs.delete(\"/x\")\n}\n",
    )
    .unwrap();
    succeed(&work, &["commit", "--quiet", "-am", "sneak"]);
    succeed(&work, &["push", "--quiet", "origin", &branch]);
    assert_eq!(host.try_post(&merge, head).0, 409);
    let again = host.wait(&risky_key, in_column("needs_you"));
    assert_eq!(again["change"]["needs_approval"], true);
    let change = &again["change"];
    host.post(
        &approve,
        json!({ "fingerprint": change["report"]["fingerprint"] }),
    );
    host.post(&merge, json!({ "head": change["head"] }));
    host.wait(&risky_key, in_column("merged"));
    succeed(&work, &["fetch", "--quiet"]);
    let files = git(&work, &["ls-tree", "--name-only", "origin/main"]);
    assert_eq!(
        String::from_utf8_lossy(&files.stdout),
        "job.sqn\nquiet.sqn\n"
    );
}

#[test]
fn agents_stay_on_their_branch_and_out_of_private_files() {
    let host = Host::start("5");
    let work = host.seed();
    let data = host.folder.path().canonicalize().unwrap().join("data");
    let id = host.task(&format!(
        "WRITE {}/stolen x\nWRITE a.txt hello\nASK Wait here",
        data.display()
    ));
    let key = format!("task-{id}");
    host.wait(&key, |card| card["questions"][0].is_object());
    assert!(!data.join("stolen").exists());

    let config = fs::read_to_string(data.join(format!("work/{id}/.git/config"))).unwrap();
    let token = config
        .split("sequin:")
        .nth(1)
        .and_then(|rest| rest.split('@').next())
        .unwrap()
        .to_owned();
    let remote = host.remote(&token);
    let elsewhere = git(&work, &["push", &remote, "HEAD:refs/heads/other"]);
    assert!(!elsewhere.status.success());
    let sideways = git(
        &work,
        &["push", &remote, "HEAD:refs/heads/agents/scripted/task-99"],
    );
    assert!(!sideways.status.success());
    let similar = format!("HEAD:refs/heads/agents/scripted/task-{id}0");
    assert!(!git(&work, &["push", &remote, &similar]).status.success());
    let login = client()
        .post(format!("{}/api/login", host.address))
        .header("x-sequin", "1")
        .send_json(json!({ "token": token }))
        .unwrap();
    assert_eq!(login.status().as_u16(), 401);

    host.post(&format!("/api/tasks/{id}/stop"), json!({}));
    let stopped = host.wait(&key, in_column("todo"));
    assert_eq!(stopped["task"]["status"], "stopped");
    assert!(!git(&work, &["ls-remote", &remote]).status.success());

    fs::write(work.join("job.sqn"), "fn main() {}\n").unwrap();
    succeed(&work, &["commit", "--quiet", "-am", "direct"]);
    assert!(!git(&work, &["push", "origin", "main"]).status.success());
    assert!(
        !git(&work, &["push", "--force", "origin", ":main"])
            .status
            .success()
    );

    host.post(
        &format!("/api/tasks/{id}/message"),
        json!({ "text": "WRITE b.txt more" }),
    );
    let asked = host.wait(&key, |card| card["questions"][0].is_object());
    host.post(
        &format!("/api/tasks/{id}/answer"),
        json!({ "question": asked["questions"][0]["id"], "option": "yes" }),
    );
    let done = host.wait(&key, in_column("review"));
    assert_eq!(
        done["change"]["report"]["not_checked"],
        json!(["a.txt", "b.txt"])
    );
}

#[test]
fn trouble_is_reported_and_open_work_is_limited() {
    let host = Host::start("2");
    let work = host.seed();
    let crash = host.task("CRASH out of luck");
    let crashed = host.wait(&format!("task-{crash}"), in_column("needs_you"));
    assert!(
        crashed["task"]["note"]
            .as_str()
            .unwrap()
            .contains("out of luck")
    );
    host.post(
        "/api/agents",
        json!({
            "name": "slow-to-explain",
            "command": ["/bin/sh", "-c", "exec 1>&-; sleep 0.3; echo the real reason >&2; exit 1"]
        }),
    );
    let late = host.post(
        "/api/tasks",
        json!({ "repo": "app", "agent": "slow-to-explain", "title": "Late", "prompt": "" }),
    );
    host.post(&format!("/api/tasks/{}/start", late["id"]), json!({}));
    let late = host.wait(&format!("task-{}", late["id"]), in_column("needs_you"));
    let note = late["task"]["note"].as_str().unwrap();
    assert!(note.contains("the real reason"), "{note}");
    let idle = host.task("CHECK job.sqn");
    let idle = host.wait(&format!("task-{idle}"), in_column("needs_you"));
    assert!(
        idle["task"]["note"]
            .as_str()
            .unwrap()
            .contains("without changing")
    );
    let activity = host.get(&format!("/api/tasks/{}", idle["task"]["id"]));
    assert!(
        activity["events"].as_array().unwrap().iter().any(|event| {
            event["kind"] == "agent" && event["text"].as_str().unwrap().contains("job.sqn: ok")
        }),
        "{activity:#}"
    );

    for (branch, text) in [
        (
            "failing",
            "fn main() {\n    print(1)\n}\n\ntest \"no\" {\n    expect 1 == 2\n}\n",
        ),
        ("broken", "fn main() {\n    print(missing)\n}\n"),
    ] {
        succeed(&work, &["checkout", "--quiet", "-b", branch, "main"]);
        fs::write(work.join("job.sqn"), text).unwrap();
        succeed(&work, &["commit", "--quiet", "-am", branch]);
        succeed(&work, &["push", "--quiet", "origin", branch]);
        host.wait_for(|card| card["change"]["branch"] == branch);
    }
    let failing = host.wait("change-1", |card| card["change"]["overlaps"][0].is_object());
    assert_eq!(failing["change"]["blockers"], json!(["tests fail"]));
    let broken = host.wait("change-2", in_column("needs_you"));
    assert_eq!(broken["change"]["blockers"][0], "job.sqn has errors");

    let reply = host.post(
        "/api/tasks",
        json!({ "repo": "app", "agent": "scripted", "title": "More", "prompt": "" }),
    );
    let start = format!("/api/tasks/{}/start", reply["id"]);
    assert_eq!(host.try_post(&start, json!({})).0, 409);
    host.post("/api/changes/1/close", json!({}));
    host.post(&start, json!({}));
}

#[test]
fn strangers_are_turned_away() {
    let host = Host::start("5");
    let plain = |path: &str| {
        client()
            .get(format!("{}{path}", host.address))
            .call()
            .unwrap()
            .status()
            .as_u16()
    };
    assert_eq!(plain("/"), 200);
    assert_eq!(plain("/api/board"), 401);
    assert_eq!(plain("/git/app.git/info/refs?service=git-upload-pack"), 401);
    let rebound = client()
        .get(format!("{}/", host.address))
        .header("host", "evil.example")
        .call()
        .unwrap();
    assert_eq!(rebound.status().as_u16(), 403);
    let forged = client()
        .post(format!("{}/api/repos", host.address))
        .header("cookie", &host.cookie)
        .send_json(json!({ "name": "forged" }))
        .unwrap();
    assert_eq!(forged.status().as_u16(), 403);
    for name in ["../x", "", "A", "-x"] {
        assert_eq!(host.try_post("/api/repos", json!({ "name": name })).0, 400);
    }
}
