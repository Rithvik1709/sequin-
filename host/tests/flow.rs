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
fn agents_see_each_other_talk_and_hand_over_work() {
    let host = Host::start("9");
    host.seed();
    let said = |id: i64, text: &str| {
        let events = host.get(&format!("/api/tasks/{id}"))["events"].clone();
        let found = events
            .as_array()
            .unwrap()
            .iter()
            .any(|event| event["text"].as_str().unwrap().contains(text));
        assert!(found, "`{text}` is missing from {events:#}");
    };
    let add = |repo: &str, title: &str, prompt: &str| {
        let task = json!({ "repo": repo, "agent": "scripted", "title": title, "prompt": prompt });
        host.post("/api/tasks", task)["id"].as_i64().unwrap()
    };
    let start = |id: i64| host.post(&format!("/api/tasks/{id}/start"), json!({}));

    let listener = add("app", "Listener", "WRITE b.txt b\nASK Hold");
    let waiter = add(
        "app",
        "Waiter",
        "TOOL read_messages {\"wait_seconds\": 30}\nWRITE w.txt w",
    );
    host.post("/api/repos", json!({ "name": "other" }));
    let outsider = add("other", "Outsider", "");
    start(listener);
    start(waiter);
    let held = host.wait(&format!("task-{listener}"), |card| {
        card["questions"][0].is_object()
    });
    let talker = add(
        "app",
        "Talker",
        &format!(
            "TOOL team {{}}\n\
             TOOL send_message {{\"task\": {listener}, \"text\": \"please\\nWRITE from-talker.txt hi\"}}\n\
             TOOL send_message {{\"task\": {waiter}, \"text\": \"the wait is over\"}}\n\
             TOOL send_message {{\"task\": {outsider}, \"text\": \"psst\"}}\n\
             TOOL send_message {{\"task\": 3000, \"text\": \"psst\"}}\n\
             TOOL hand_over {{\"agent\": \"nobody\", \"title\": \"x\", \"instructions\": \"y\"}}\n\
             TOOL hand_over {{\"agent\": \"scripted\", \"title\": \"Finish it\", \"instructions\": \"WRITE c.txt c\"}}"
        ),
    );
    start(talker);
    let next = talker + 1;
    let handed = host.wait(&format!("task-{next}"), in_column("todo"));
    assert_eq!(
        handed["handed_over_by"],
        json!({ "task": talker, "agent": "scripted" })
    );
    assert_eq!(handed["task"]["status"], "todo");
    let gave = host.wait(&format!("task-{talker}"), in_column("closed"));
    assert_eq!(gave["task"]["note"], format!("Handed over to task {next}."));
    said(talker, "waiting for a person");
    said(
        talker,
        &format!("task {outsider} is not in this repository"),
    );
    said(talker, "task 3000 is not in this repository");
    said(talker, "there is no agent called `nobody`");

    let waited = host.wait(&format!("task-{waiter}"), in_column("review"));
    assert_eq!(waited["message"]["text"], "the wait is over");
    said(
        waiter,
        &format!("from scripted (task {talker}): the wait is over"),
    );

    host.post(
        &format!("/api/tasks/{listener}/answer"),
        json!({ "question": held["questions"][0]["id"], "option": "yes" }),
    );
    let heard = host.wait(&format!("task-{listener}"), in_column("review"));
    assert_eq!(
        heard["change"]["report"]["changed"],
        json!(["b.txt", "from-talker.txt"])
    );

    let late = add(
        "app",
        "Late",
        &format!("TOOL send_message {{\"task\": {next}, \"text\": \"WRITE d.txt d\"}}"),
    );
    start(late);
    host.wait(&format!("task-{late}"), in_column("needs_you"));
    said(late, "It is not running");
    start(next);
    let finished = host.wait(&format!("task-{next}"), in_column("review"));
    assert_eq!(
        finished["change"]["report"]["changed"],
        json!(["c.txt", "d.txt"])
    );
    said(next, "WRITE d.txt d");

    let quiet = add("app", "Quiet", "");
    let flood = format!("TOOL send_message {{\"task\": {quiet}, \"text\": \"x\"}}\n").repeat(21);
    let flooder = add("app", "Flooder", &flood);
    start(flooder);
    host.wait(&format!("task-{flooder}"), in_column("needs_you"));
    said(flooder, "which is the limit");

    for token in [&host.token, &"0".repeat(64)] {
        let refused = client()
            .post(format!("{}/agent/team", host.address))
            .header("authorization", format!("Bearer {token}"))
            .send_json(json!({}))
            .unwrap();
        assert_eq!(refused.status().as_u16(), 401);
    }
}

#[test]
fn messages_reach_any_free_agent_and_wake_finished_ones() {
    let host = Host::start("9");
    host.seed();
    let add = |title: &str, prompt: &str| {
        let task = json!({ "repo": "app", "agent": "scripted", "title": title, "prompt": prompt });
        host.post("/api/tasks", task)["id"].as_i64().unwrap()
    };
    let start = |id: i64| host.post(&format!("/api/tasks/{id}/start"), json!({}));
    let waiting = || host.get("/api/board")["posts"].as_array().unwrap().len();
    let changed = |files: Value| move |card: &Value| card["change"]["report"]["changed"] == files;

    let busy = add("Busy", "WRITE a.txt a");
    host.post(
        &format!("/api/tasks/{busy}/message"),
        json!({ "text": "ASK Hold" }),
    );
    let held = host.wait(&format!("task-{busy}"), |card| {
        card["questions"][0].is_object()
    });
    host.post(
        "/api/posts",
        json!({ "repo": "app", "text": "WRITE from-ada.txt hi" }),
    );
    let data = host.folder.path().join("data");
    let shell = |arguments: &[&str]| {
        let output = Command::new(env!("CARGO_BIN_EXE_sequin-host"))
            .env("SEQUIN_DATA", &data)
            .arg("board")
            .args(arguments)
            .output()
            .unwrap();
        String::from_utf8(output.stdout).unwrap()
    };
    assert!(shell(&["WRITE from-shell.txt hi"]).contains("Posted to app"));
    let listed = shell(&[]);
    assert!(
        listed.contains("ada (app): WRITE from-ada.txt hi"),
        "{listed}"
    );
    assert!(
        listed.contains("you (app): WRITE from-shell.txt hi"),
        "{listed}"
    );
    assert_eq!(waiting(), 2);
    host.post(
        &format!("/api/tasks/{busy}/answer"),
        json!({ "question": held["questions"][0]["id"], "option": "yes" }),
    );
    let done = host.wait(
        &format!("task-{busy}"),
        changed(json!(["a.txt", "from-ada.txt", "from-shell.txt"])),
    );
    assert_eq!(done["picked_up"]["text"], "WRITE from-shell.txt hi");
    assert_eq!(waiting(), 0);
    host.wait(&format!("task-{busy}"), in_column("review"));

    let sender = add("Sender", "WRITE s.txt s");
    let text = format!("TOOL send_message {{\"task\": {busy}, \"text\": \"WRITE woken.txt hi\"}}");
    host.post(
        &format!("/api/tasks/{sender}/message"),
        json!({ "text": text }),
    );
    host.wait(
        &format!("task-{busy}"),
        changed(json!([
            "a.txt",
            "from-ada.txt",
            "from-shell.txt",
            "woken.txt"
        ])),
    );
    host.wait(&format!("task-{sender}"), in_column("review"));
    host.wait(&format!("task-{busy}"), in_column("review"));

    let text = format!("TOOL send_message {{\"task\": {busy}, \"text\": \"SAY hello again\"}}");
    for _ in 0..3 {
        host.post(
            &format!("/api/tasks/{sender}/message"),
            json!({ "text": text }),
        );
        host.wait(&format!("task-{sender}"), in_column("review"));
        host.wait(&format!("task-{busy}"), in_column("review"));
    }
    let activity = host.get(&format!("/api/tasks/{sender}"));
    let told = |text: &str| {
        activity["events"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|event| {
                event["kind"] == "agent" && event["text"].as_str().unwrap().contains(text)
            })
            .count()
    };
    assert_eq!(told("starting again"), 3, "{activity:#}");
    assert_eq!(told("when a person starts it"), 1, "{activity:#}");

    let poster = add(
        "Poster",
        "TOOL send_message {\"text\": \"WRITE p.txt p\"}\nWRITE q.txt q",
    );
    start(poster);
    let own = host.wait(&format!("task-{poster}"), in_column("review"));
    assert_eq!(own["change"]["report"]["changed"], json!(["q.txt"]));
    let post = host.get("/api/board")["posts"][0].clone();
    assert_eq!(post["author"], "scripted");
    let taken = host.post(
        &format!("/api/posts/{}/start", post["id"]),
        json!({ "agent": "scripted" }),
    );
    host.wait(&format!("task-{}", taken["id"]), changed(json!(["p.txt"])));
    let again = host.try_post(
        &format!("/api/posts/{}/start", post["id"]),
        json!({ "agent": "scripted" }),
    );
    assert_eq!(again.0, 409);

    let unwanted = host.post("/api/posts", json!({ "repo": "app", "text": "never mind" }));
    host.post(&format!("/api/posts/{}/remove", unwanted["id"]), json!({}));
    assert_eq!(waiting(), 0);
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

#[test]
fn changing_a_shared_file_rechecks_the_programs_that_import_it() {
    let host = Host::start("5");
    let work = host.seed();
    fs::create_dir(work.join("lib")).unwrap();
    fs::write(
        work.join("lib/greet.sqn"),
        "fn greet() -> Text {\n    \"hi\"\n}\n",
    )
    .unwrap();
    fs::write(
        work.join("app.sqn"),
        "import { greet } from \"lib/greet.sqn\"\n\nfn main() {\n    print(greet())\n}\n\ntest \"greets\" {\n    expect greet() == \"hi\"\n}\n",
    )
    .unwrap();
    succeed(&work, &["checkout", "--quiet", "-b", "agents/ada/base"]);
    succeed(&work, &["add", "."]);
    succeed(&work, &["commit", "--quiet", "-m", "share"]);
    succeed(&work, &["push", "--quiet", "origin", "agents/ada/base"]);
    let on = |branch: &'static str| {
        move |card: &Value| card["change"]["branch"] == branch && card["change"]["status"] == "open"
    };
    host.wait_for(|card| on("agents/ada/base")(card) && card["column"] == "review");
    let board = host.get("/api/board");
    let cards = board["cards"].as_array().unwrap();
    let change = &cards
        .iter()
        .find(|card| on("agents/ada/base")(card))
        .unwrap()["change"];
    assert_eq!(change["report"]["tests"]["state"], "passed", "{change:#}");
    host.post(
        &format!("/api/changes/{}/merge", change["id"]),
        json!({ "head": change["head"] }),
    );

    let push = |branch: &str, source: &str| {
        succeed(
            &work,
            &["checkout", "--quiet", "-b", branch, "agents/ada/base"],
        );
        fs::write(work.join("lib/greet.sqn"), source).unwrap();
        succeed(&work, &["commit", "--quiet", "-am", branch]);
        succeed(&work, &["push", "--quiet", "origin", branch]);
    };
    push(
        "agents/ada/sneaky",
        "fn greet() -> Text uses env.read(\"KEY\") {\n    env.read(\"KEY\").unwrap_or(\"hi\")\n}\n",
    );
    push("agents/ada/broken", "fn greet() -> Int {\n    1\n}\n");
    for branch in ["agents/ada/sneaky", "agents/ada/broken"] {
        host.wait_for(|card| {
            card["change"]["branch"] == branch
                && card["change"]["report"]["files"]
                    .as_array()
                    .is_some_and(|files| {
                        files.iter().any(|file| {
                            file["path"] == "app.sqn"
                                && !file["problems"].as_array().unwrap().is_empty()
                        })
                    })
        });
    }
    let board = host.get("/api/board");
    for card in board["cards"].as_array().unwrap() {
        let change = &card["change"];
        if change["status"] != "open" {
            continue;
        }
        let merge = format!("/api/changes/{}/merge", change["id"]);
        assert_eq!(
            host.try_post(&merge, json!({ "head": change["head"] })).0,
            409
        );
    }
}

#[test]
fn agents_stop_at_their_time_and_cost_limits() {
    let host = Host::start("9");
    host.seed();
    let add = |title: &str, prompt: &str, minutes: Value, cost: Value| {
        let task = json!({
            "repo": "app", "agent": "scripted", "title": title, "prompt": prompt,
            "max_minutes": minutes, "max_cost": cost
        });
        host.post("/api/tasks", task)["id"].as_i64().unwrap()
    };
    let start = |id: i64| host.post(&format!("/api/tasks/{id}/start"), json!({}));
    let message = |id: i64, text: &str| {
        host.post(&format!("/api/tasks/{id}/message"), json!({ "text": text }))
    };
    let said = |id: i64, text: &str| {
        let events = host.get(&format!("/api/tasks/{id}"))["events"].to_string();
        assert!(events.contains(text), "`{text}` is missing from {events}");
    };
    let limited = |card: &Value| card["task"]["status"] == "limit";
    let key = |id: i64| format!("task-{id}");

    for (minutes, cost) in [
        (json!(0), json!(1)),
        (json!(5), json!(-1)),
        (json!(2000), json!(1)),
    ] {
        let task = json!({
            "repo": "app", "agent": "scripted", "title": "x", "prompt": "",
            "max_minutes": minutes, "max_cost": cost
        });
        assert_eq!(host.try_post("/api/tasks", task).0, 400);
    }

    let spender = add(
        "Spender",
        "BUDGET budget-is\nWRITE half.txt half\nSPEND 1.5\nSLEEP 2\nWRITE rest.txt rest\nSPEND 0.3",
        Value::Null,
        json!(1),
    );
    start(spender);
    host.wait(&key(spender), |card| card["task"]["status"] == "working");
    message(spender, "WRITE late.txt late");
    let stopped = host.wait(&key(spender), limited);
    assert_eq!(stopped["column"], "needs_you");
    assert_eq!(stopped["limits"], json!({ "minutes": 30.0, "cost": 1.0 }));
    let note = stopped["task"]["note"].as_str().unwrap();
    assert!(note.contains("spending 1.50. Its limit is 1.00."), "{note}");
    assert!(stopped["change"].is_null());
    said(spender, "budget-is 1.0");

    let ended = add(
        "Ended",
        "WRITE done.txt done\nSPEND 3",
        Value::Null,
        json!(2),
    );
    start(ended);
    let ended_card = host.wait(&key(ended), in_column("review"));
    assert_eq!(ended_card["task"]["cost"], 3.0);
    let waker = add(
        "Waker",
        &format!("WRITE k.txt k\nTOOL send_message {{\"task\": {ended}, \"text\": \"more\"}}"),
        Value::Null,
        Value::Null,
    );
    start(waker);
    host.wait(&key(waker), in_column("review"));
    said(waker, "when a person starts it");

    let slow = add(
        "Slow",
        "ASK Hold\nWRITE a.txt a\nSLEEP 9",
        json!(0.025),
        Value::Null,
    );
    start(slow);
    let asked = host.wait(&key(slow), |card| card["questions"][0].is_object());
    std::thread::sleep(Duration::from_millis(2000));
    let still = host.wait(&key(slow), |_| true);
    assert_eq!(still["task"]["status"], "working", "{still:#}");
    host.post(
        &format!("/api/tasks/{slow}/answer"),
        json!({ "question": asked["questions"][0]["id"], "option": "yes" }),
    );
    let stopped = host.wait(&key(slow), limited);
    let note = stopped["task"]["note"].as_str().unwrap();
    assert!(note.contains("after 0.025 minutes of work"), "{note}");
    assert!(stopped["task"]["used_minutes"].as_f64().unwrap() >= 0.025);
    let kept = host.folder.path().join(format!("data/work/{slow}/a.txt"));
    assert!(kept.exists());

    let sum = add("Sum", "WRITE s.txt s\nSPEND 0.6", Value::Null, json!(1));
    start(sum);
    host.wait(&key(sum), in_column("review"));
    message(sum, "SAY again");
    let twice = host.wait(&key(sum), |card| {
        card["task"]["cost"] == 1.2 && card["column"] == "review"
    });
    assert_eq!(twice["task"]["used_cost"], 0.6);
}

#[test]
fn messages_survive_a_limit_and_old_data_still_opens() {
    let host = Host::start("9");
    host.seed();
    for (cost, text) in [(0.02, "ASK Later"), (0.5, "ASK Later\nSPEND 1\nSLEEP 9")] {
        let task = json!({
            "repo": "app", "agent": "scripted", "title": "Cut short",
            "prompt": "WRITE a.txt a\nASK Hold", "max_cost": cost
        });
        let id = host.post("/api/tasks", task)["id"].as_i64().unwrap();
        let answer = |title: &str| {
            let card = host.wait(&format!("task-{id}"), |card| {
                card["questions"][0]["title"] == title
            });
            host.post(
                &format!("/api/tasks/{id}/answer"),
                json!({ "question": card["questions"][0]["id"], "option": "yes" }),
            );
        };
        host.post(&format!("/api/tasks/{id}/start"), json!({}));
        host.wait(&format!("task-{id}"), |card| {
            card["questions"][0].is_object()
        });
        host.post(&format!("/api/tasks/{id}/message"), json!({ "text": text }));
        answer("Hold");
        if cost > 0.1 {
            answer("Later");
        }
        host.wait(&format!("task-{id}"), |card| {
            card["task"]["status"] == "limit"
        });
        host.post(&format!("/api/tasks/{id}/start"), json!({}));
        answer("Hold");
        answer("Later");
    }

    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("sequin.db");
    let store = sequin_host::store::Store::open(&path).unwrap();
    store.add_repo("app").unwrap();
    store.add_agent("old", &["x".to_owned()]).unwrap();
    let id = store.add_task("app", "old", "Before", "").unwrap();
    drop(store);
    let database = rusqlite::Connection::open(&path).unwrap();
    for column in [
        "max_minutes",
        "max_cost",
        "used_minutes",
        "used_cost",
        "pending",
    ] {
        database
            .execute(&format!("ALTER TABLE tasks DROP COLUMN {column}"), [])
            .unwrap();
    }
    drop(database);
    for _ in 0..2 {
        let store = sequin_host::store::Store::open(&path).unwrap();
        let task = store.task(id).unwrap();
        assert_eq!((task.title.as_str(), task.max_cost), ("Before", None));
        assert_eq!(task.used_cost, 0.0);
    }
}
