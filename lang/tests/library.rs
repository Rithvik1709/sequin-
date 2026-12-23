use anthropic::transport::mock::MockHttpClient;
use sequin_lang::capability::{Capabilities, Capability};
use sequin_lang::gateway::Gateway;
use sequin_lang::helpers::{Progress, ToolServer};
use sequin_lang::interpreter::{Budget, Interpreter};
use sequin_lang::{analyse, with_large_stack};
use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;

fn grants(allow: &[&str]) -> Capabilities {
    allow
        .iter()
        .map(|text| Capability::parse(text).unwrap())
        .collect()
}

fn run_in(source: &str, gateway: Gateway) -> String {
    let project = analyse(source).unwrap_or_else(|problems| {
        let shown: Vec<_> = problems.iter().map(ToString::to_string).collect();
        panic!("{}", shown.join("\n"))
    });
    let mut output = Vec::new();
    let result =
        Interpreter::new(&project, gateway, Budget::default(), &mut output).run_main(Vec::new());
    let mut text = String::from_utf8(output).unwrap();
    match result {
        Ok(Ok(())) => {}
        Ok(Err(message)) => text.push_str(&format!("failed: {message}\n")),
        Err(fault) => text.push_str(&format!("fault: {}\n", fault.detail)),
    }
    text
}

fn run(source: &str, allow: &[&str]) -> String {
    with_large_stack(|| run_in(source, Gateway::new(grants(allow), None)))
}

fn show(expressions: &[(&str, &str)]) {
    let body: String = expressions
        .iter()
        .map(|(code, _)| format!("    print({code})\n"))
        .collect();
    let output = run(&format!("fn main() {{\n{body}}}\n"), &[]);
    let lines: Vec<_> = output.lines().collect();
    for (index, (code, expected)) in expressions.iter().enumerate() {
        assert_eq!(lines.get(index), Some(expected), "{code}\n{output}");
    }
}

fn faults(code: &str, expected: &str) {
    let output = run(&format!("fn main() {{\n    print({code})\n}}\n"), &[]);
    assert!(output.contains(expected), "{code}: {output}");
}

fn problems(source: &str) -> String {
    with_large_stack(|| {
        let found = analyse(source).err().unwrap_or_default();
        let shown: Vec<_> = found.iter().map(ToString::to_string).collect();
        shown.join("\n")
    })
}

#[test]
fn lists_numbers_and_text() {
    show(&[
        ("[3, 1, 2].sum()", "6"),
        ("[0.5, 0.25].sum()", "0.75"),
        ("[1.5].filter(fn(n) { n > 9.0 }).sum()", "0.0"),
        ("[1].filter(fn(n) { n > 9 }).sum()", "0"),
        ("[].sum()", "0"),
        ("[3, 1, 2].max()", "Some(3)"),
        ("[\"b\", \"a\"].min()", "Some(\"a\")"),
        ("[1].slice(0, 0).max()", "None"),
        ("[4, 5].first()", "Some(4)"),
        ("[4, 5].last()", "Some(5)"),
        ("[4, 5, 6].find(fn(n) { n > 4 })", "Some(5)"),
        ("[4, 5].any(fn(n) { n == 5 })", "true"),
        ("[4, 5].all(fn(n) { n == 5 })", "false"),
        ("[1].slice(0, 0).all(fn(n) { n == 5 })", "true"),
        ("[2, 1, 2].unique()", "[2, 1]"),
        (
            "[\"ccc\", \"a\", \"bb\"].sort_by(fn(t) { t.len() })",
            "[\"a\", \"bb\", \"ccc\"]",
        ),
        ("1..4", "[1, 2, 3]"),
        ("0..2 + 1", "[0, 1, 2]"),
        ("5..1", "[]"),
        ("(0..5).filter(fn(n) { n % 2 == 0 })", "[0, 2, 4]"),
        ("(-7).abs()", "7"),
        ("2.pow(10)", "1024"),
        ("9.0.sqrt()", "3.0"),
        ("2.0.pow(0.5).round_to(3)", "1.414"),
        ("2.7.floor()", "2"),
        ("2.1.ceil()", "3"),
        ("3.max(8)", "8"),
        ("\"héllo\".index_of(\"l\")", "Some(2)"),
        ("\"héllo\".index_of(\"z\")", "None"),
        ("\"ab\".repeat(3)", "ababab"),
        ("\"7\".pad_start(3, \"0\")", "007"),
        ("\"é\".pad_end(3, \".\")", "é.."),
        ("\"né\".chars()", "[\"n\", \"é\"]"),
        ("\"a1 b22\".find_all(\"[0-9]+\")", "[\"1\", \"22\"]"),
        ("\"a@b.com\".matches(\"^[^@]+@[^@]+$\")", "true"),
        (
            "\"order 42\".capture(\"order ([0-9]+)\")",
            "Some([\"order 42\", \"42\"])",
        ),
        ("\"a-b\".replace_all(\"(a)-(b)\", \"$2-$1\")", "b-a"),
    ]);
    faults("[9223372036854775807, 1].sum()", "R106");
    faults("2.pow(64)", "R106");
    faults("2.pow(-1)", "R107");
    faults("(-1.0).sqrt()", "R107");
    faults("\"a\".repeat(99999999999)", "B102");
    faults("0..9999999999", "B100");
    faults("\"a\".matches(\"(\" + \"\")", "R107");
    faults("\"a\".pad_start(3, \"\")", "R107");
    let loops = "fn main() {\n    var total = 0\n    for i in 1..4 {\n        total = total + i\n    }\n    print(total)\n}\n";
    assert_eq!(run(loops, &[]), "6\n");
}

#[test]
fn dates_csv_and_json() {
    show(
        &[
            ("dates.parse(\"2026-12-23\")", "Ok(2026-12-23)"),
            (
                "dates.parse(\"2026-02-29\")",
                "Err(\"`2026-02-29` is not a date such as 2026-12-23\")",
            ),
            ("dates.parse(\"2024-02-29\").is_ok()", "true"),
            ("dates.parse(\"26-1-1\").is_err()", "true"),
            ("dates.from_seconds(0)", "1970-01-01"),
            ("dates.from_seconds(-1)", "1969-12-31"),
            ("dates.from_seconds(0).weekday()", "Thursday"),
            ("dates.from_seconds(0).add_days(20445)", "2025-12-23"),
            (
                "dates.from_seconds(0).days_until(dates.from_seconds(172800))",
                "2",
            ),
            (
                "dates.from_seconds(0).format(\"dddd D MMMM YYYY, DD/MM\")",
                "Thursday 1 January 1970, 01/01",
            ),
            ("dates.from_seconds(0) < dates.from_seconds(86400)", "true"),
            (
                "[dates.from_seconds(86400), dates.from_seconds(0)].sort()",
                "[1970-01-02, 1970-01-01]",
            ),
            (
                "csv.parse(\"a,\\\"b,\\\"\\\"c\\\"\\r\\n\\n1,\\n\")",
                "Ok([[\"a\", \"b,\\\"c\"], [\"1\", \"\"]])",
            ),
            ("csv.parse(\"a,\\\"b\").is_err()", "true"),
            (
                "csv.parse(csv.write([[\"x,y\", \"\\\"\"], [\"\"]]))",
                "Ok([[\"x,y\", \"\\\"\"], [\"\"]])",
            ),
            ("json.from([Some(1), None])", "[1,null]"),
            (
                "json.from(map.empty().set(\"when\", dates.from_seconds(0)))",
                "{\"when\":\"1970-01-01\"}",
            ),
        ]
        .map(|(code, expected)| {
            if expected.starts_with("[1970-01-02") {
                (code, "[1970-01-01, 1970-01-02]")
            } else {
                (code, expected)
            }
        }),
    );
    faults("dates.from_seconds(0).add_days(9999999)", "R107");
    let record = "enum Size {\n    Small\n    Other(Int)\n}\nrecord Item {\n    name: Text\n    size: Size\n}\nfn main() {\n    print(json.from([Item(name: \"a\", size: Size.Small), Item(name: \"b\", size: Size.Other(3))]))\n}\n";
    assert_eq!(
        run(record, &[]),
        "[{\"name\":\"a\",\"size\":\"Small\"},{\"name\":\"b\",\"size\":{\"Other\":3}}]\n"
    );
    for year in (1..=9999).step_by(7) {
        for month in 1..=12 {
            let day = sequin_lang::library::day_of(year, month, 28);
            assert_eq!(sequin_lang::library::parts_of(day), (year, month, 28));
        }
    }
}

#[test]
fn files_can_be_moved_only_with_every_permission() {
    let folder = tempfile::tempdir().unwrap();
    let at = |name: &str| folder.path().join(name).to_string_lossy().into_owned();
    fs::create_dir(at("in")).unwrap();
    fs::create_dir(at("out")).unwrap();
    fs::write(at("in/a.txt"), "one\n").unwrap();
    let (input, out) = (at("in"), at("out"));
    let uses = format!("fs.read(\"{input}\"), fs.delete(\"{input}\"), fs.write(\"{out}\")");
    let source = format!(
        "fn main() -> Result<Unit, Text> uses {uses} {{\n    print(fs.exists(\"{input}/a.txt\"))\n    fs.make_folder(\"{out}/new\")?\n    fs.make_folder(\"{out}/new\")?\n    fs.copy(\"{input}/a.txt\", \"{out}/new/b.txt\")?\n    fs.append(\"{out}/new/b.txt\", \"two\\n\")?\n    fs.move(\"{input}/a.txt\", \"{out}/c.txt\")?\n    print(fs.exists(\"{input}/a.txt\"))\n    Ok(())\n}}\n"
    );
    let allow = [
        format!("fs.read(\"{input}\")"),
        format!("fs.delete(\"{input}\")"),
        format!("fs.write(\"{out}\")"),
    ];
    let allow: Vec<_> = allow.iter().map(String::as_str).collect();
    assert_eq!(run(&source, &allow), "true\nfalse\n");
    assert_eq!(
        fs::read_to_string(at("out/new/b.txt")).unwrap(),
        "one\ntwo\n"
    );
    assert_eq!(fs::read_to_string(at("out/c.txt")).unwrap(), "one\n");

    let missing = problems(
        "fn main() uses fs.read(\"in\"), fs.write(\"out\") {\n    let _ = fs.move(\"in/a\", \"out/a\")\n}\n",
    );
    assert!(
        missing.contains("P101") && missing.contains("delete files"),
        "{missing}"
    );
    let sideways = "fn go(to: Text) -> Result<Unit, Text> uses fs.read(\"IN\"), fs.write(\"OUT/new\") {\n    fs.copy(\"IN/none.txt\", to)\n}\nfn main() uses fs.read(\"IN\"), fs.write(\"OUT/new\") {\n    print(go(\"OUT/c.txt\"))\n}\n"
        .replace("IN", &input)
        .replace("OUT", &out);
    let narrow = [
        format!("fs.read(\"{input}\")"),
        format!("fs.write(\"{out}/new\")"),
    ];
    let narrow: Vec<_> = narrow.iter().map(String::as_str).collect();
    assert!(run(&sideways, &narrow).contains("P201"));
    assert_eq!(fs::read_to_string(at("out/c.txt")).unwrap(), "one\n");
}

fn serve(replies: Vec<&'static str>) -> (u16, std::thread::JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let thread = std::thread::spawn(move || {
        let mut seen = Vec::new();
        for reply in replies {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = Vec::new();
            let mut part = [0; 4096];
            loop {
                let size = stream.read(&mut part).unwrap();
                request.extend(&part[..size]);
                let text = String::from_utf8_lossy(&request).to_lowercase();
                let Some((head, body)) = text.split_once("\r\n\r\n") else {
                    continue;
                };
                let length = head
                    .lines()
                    .find_map(|line| line.strip_prefix("content-length: "))
                    .map_or(0, |length| length.parse().unwrap());
                if size == 0 || body.len() >= length {
                    break;
                }
            }
            seen.push(String::from_utf8(request).unwrap());
            stream.write_all(reply.as_bytes()).unwrap();
        }
        seen
    });
    (port, thread)
}

#[test]
fn login_keys_reach_the_server_but_nothing_else() {
    let (port, thread) = serve(vec![
        "HTTP/1.1 404 Not Found\r\nX-Left: 9\r\nContent-Length: 4\r\nConnection: close\r\n\r\ngone",
        "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok",
    ]);
    let site = format!("127.0.0.1:{port}");
    let source = format!(
        "fn main() -> Result<Unit, Text> uses env.read(\"HOME\"), http.get(\"localhost:{port}\"), http.post(\"localhost:{port}\") {{\n    let key = env.secret(\"HOME\").ok_or(\"none\")?\n    print(key)\n    print(f\"{{[key]}}\")\n    let head = map.empty().set(\"X-App\", \"tea\")\n    let keys = map.empty().set(\"Authorization\", key.with_prefix(\"Bearer \"))\n    let first = http.request(\"GET\", \"http://localhost:{port}/a?q=1\", head, keys, \"\")?\n    print(f\"{{first.status()}} {{first.body()}} {{first.header(\"x-left\")}}\")\n    let next = http.request(\"PUT\", \"http://localhost:{port}/b\", head, keys, \"{{}}\")?\n    print(next)\n    Ok(())\n}}\n"
    )
    .replace("localhost", "127.0.0.1");
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("log");
    let log = fs::File::create(&path).unwrap();
    let allow = [
        "env.read(\"HOME\")".to_owned(),
        format!("http.get(\"{site}\")"),
        format!("http.post(\"{site}\")"),
    ];
    let allow: Vec<_> = allow.iter().map(String::as_str).collect();
    let gateway = Gateway::new(grants(&allow), Some(log));
    let output = with_large_stack(|| run_in(&source, gateway));
    assert_eq!(
        output,
        "(hidden)\n[(hidden)]\n404 gone Some(\"9\")\nResponse(200)\n"
    );
    let home = std::env::var("HOME").unwrap();
    let seen = thread.join().unwrap();
    assert!(seen[0].starts_with("GET /a?q=1 "));
    assert!(seen[0].contains(&format!("Bearer {home}\r\n")));
    assert!(seen[1].starts_with("PUT /b ") && seen[1].ends_with("{}"));
    let log = fs::read_to_string(&path).unwrap();
    assert!(!log.contains(&home) && !log.contains("q=1"), "{log}");
    assert!(log.contains("\"action\":\"http.post\""));
}

#[test]
fn keys_cannot_be_turned_into_text() {
    let with = |line: &str| {
        problems(&format!(
            "record Box {{\n    key: Secret\n}}\nfn use_key(key: Secret) {{\n    {line}\n}}\n"
        ))
    };
    for line in [
        "let text: Text = key",
        "print(key + \"\")",
        "print(key.to_text())",
        "print(key == key)",
        "print(json.from(key))",
        "print(json.from([Box(key: key)]))",
        "let _ = map.empty().set(\"a\", \"b\").set(\"c\", key)",
    ] {
        assert!(!with(line).is_empty(), "{line}");
    }
    let hidden = "fn main() {\n    let _ = http.request(\"GET\", \"https://a.com\", map.empty(), map.empty(), \"\")\n}\n";
    assert!(problems(hidden).contains("P101"));
    let wrong = "fn main() uses http.get(\"a.com\") {\n    let _ = http.request(\"DELETE\", \"https://a.com\", map.empty(), map.empty(), \"\")\n}\n";
    assert!(problems(wrong).contains("send data to a.com"));
    let vague = "fn go(kind: Text) uses http.get(\"a.com\") {\n    let _ = http.request(kind, \"https://a.com\", map.empty(), map.empty(), \"\")\n}\n";
    assert!(problems(vague).contains("P103"));
    assert!(problems("fn a() -> Bool {\n    \"a\".matches(\"(\")\n}\n").contains("T109"));
}

#[test]
fn ai_models_are_asked_within_an_allowance() {
    let reply = |text: &str, stop: &str, used: u32| {
        format!(
            "{{\"id\":\"msg_1\",\"type\":\"message\",\"role\":\"assistant\",\"model\":\"claude-opus-5-6\",\"content\":[{{\"type\":\"text\",\"text\":\"{text}\"}}],\"stop_reason\":\"{stop}\",\"stop_sequence\":null,\"usage\":{{\"input_tokens\":{used},\"output_tokens\":{used}}}}}"
        )
    };
    let source = "fn main() uses ai.ask(\"claude-opus-5-6\") {\n    print(ai.ask(\"claude-opus-5-6\", \"Say hi\"))\n    print(ai.ask(\"claude-opus-5-6\", \"Again\"))\n    print(ai.ask(\"claude-opus-5-6\", \"More\"))\n}\n";
    let allow = ["ai.ask(\"claude-opus-5-6\")"];
    let api = MockHttpClient::new();
    api.push_json(200, reply("Hi", "end_turn", 100));
    api.push_json(200, reply("", "refusal", 450));
    let mut gateway = Gateway::new(grants(&allow), None);
    gateway.models.client = Some(api.client());
    gateway.models.tokens_left = 1000;
    let output = with_large_stack(|| run_in(source, gateway));
    let lines: Vec<_> = output.lines().collect();
    assert_eq!(lines[0], "Ok(\"Hi\")", "{output}");
    assert_eq!(lines[1], "Err(\"claude-opus-5-6 declined to answer\")");
    assert!(lines[2].contains("raise --ai-tokens"), "{output}");
    let sent = api.requests();
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[0].json()["model"], "claude-opus-5-6");
    assert_eq!(sent[0].json()["max_tokens"], 999);
    assert!(run(source, &[]).contains("P200"));
    let other = "fn main() uses ai.ask(\"claude-haiku-5-5\") {\n    let _ = ai.ask(\"claude-opus-5-6\", \"x\")\n}\n";
    assert!(problems(other).contains("P101"));
    let hidden = "fn go(model: Text) -> Result<Text, Text> uses ai.ask(\"claude-haiku-5-5\") {\n    ai.ask(model, \"x\")\n}\nfn main() uses ai.ask(\"claude-haiku-5-5\") {\n    print(go(\"claude-opus-5-6\"))\n}\n";
    assert!(run(hidden, &["ai.ask(\"claude-haiku-5-5\")"]).contains("P201"));
}

#[test]
fn tools_are_called_through_their_server() {
    let script = r#"read a; echo '{"jsonrpc":"2.0","id":1,"result":{}}'; read b
read c; case "$c" in *'"name":"add"'*'"arguments":{"a":1}'*|*'"arguments":{"a":1}'*'"name":"add"'*) ;; *) exit 1 ;; esac
echo 'not json'; echo '{"jsonrpc":"2.0","id":9,"method":"ping"}'; read d
echo '{"jsonrpc":"2.0","id":2,"result":{"content":[{"type":"text","text":"2"}],"structuredContent":{"sum":2}}}'
read e; echo '{"jsonrpc":"2.0","id":3,"result":{"isError":true,"content":[{"type":"text","text":"too big"}]}}'
read f"#;
    let source = "fn main() uses tools.call(\"maths\") {\n    let input = json.from(map.empty().set(\"a\", 1))\n    print(tools.call(\"maths/add\", input))\n    print(tools.call(\"maths/add\", input))\n    print(tools.call(\"maths/add\", input))\n    print(tools.call(\"maths/add\", json.from(1)))\n}\n";
    let mut gateway = Gateway::new(grants(&["tools.call(\"maths\")"]), None);
    gateway.tools.known.insert(
        "maths".to_owned(),
        ToolServer {
            command: "/bin/sh".to_owned(),
            arguments: vec!["-c".to_owned(), script.to_owned()],
            environment: Vec::new(),
        },
    );
    let output = with_large_stack(|| run_in(source, gateway));
    let lines: Vec<_> = output.lines().collect();
    assert_eq!(lines[0], "Ok({\"sum\":2})", "{output}");
    assert_eq!(lines[1], "Err(\"too big\")");
    assert!(lines[2].contains("stopped or took too long"), "{output}");
    assert!(lines[3].contains("needs a record or a map"));
    let narrow = "fn main() uses tools.call(\"maths/add\") {\n    let _ = tools.call(\"maths/delete\", json.from(1))\n}\n";
    assert!(problems(narrow).contains("use the tool maths/delete"));
    let unknown = "fn main() uses tools.call(\"gone\") {\n    print(tools.call(\"gone/x\", json.from(map.empty().set(\"a\", 1))))\n}\n";
    assert!(run(unknown, &["tools.call(\"gone\")"]).contains("no tool server called `gone`"));
}

#[test]
fn progress_lasts_between_runs() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("saved.json");
    let source = "fn main() -> Result<Unit, Text> uses progress.keep {\n    let before = progress.load(\"n\").unwrap_or(json.from(0)).as_int().unwrap_or(0)\n    print(before)\n    progress.store(\"n\", json.from(before + 1))\n}\n";
    for expected in ["0\n", "1\n", "2\n"] {
        let mut gateway = Gateway::new(grants(&["progress.keep"]), None);
        gateway.progress = Some(Progress::open(path.clone()).unwrap());
        assert_eq!(with_large_stack(|| run_in(source, gateway)), expected);
    }
    assert_eq!(fs::read_to_string(&path).unwrap(), "{\"n\":3}");
    assert!(run(source, &["progress.keep"]).contains("P203"));
    fs::write(&path, "[1]").unwrap();
    assert!(Progress::open(path).is_err());
}
