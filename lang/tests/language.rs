use sequin_lang::capability::{Capabilities, Capability};
use sequin_lang::diff::compare;
use sequin_lang::gateway::Gateway;
use sequin_lang::interpreter::{Budget, FaultKind, Interpreter};
use sequin_lang::{analyse, format, parser, with_large_stack};
use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::time::Duration;

#[derive(Debug)]
struct Run {
    output: String,
    fault: Option<(FaultKind, String)>,
    failure: Option<String>,
}

fn grants(list: &[&str]) -> Capabilities {
    list.iter()
        .map(|text| Capability::parse(text).unwrap())
        .collect()
}

fn run_with(source: &str, allow: &[&str], budget: Budget) -> Run {
    let allow = grants(allow);
    with_large_stack(move || {
        let program = analyse(source).unwrap_or_else(|problems| {
            panic!(
                "{}",
                problems
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join("\n")
            )
        });
        let mut output = Vec::new();
        let result = Interpreter::new(&program, Gateway::new(allow, None), budget, &mut output)
            .run_main(Vec::new());
        let (fault, failure) = match result {
            Ok(Ok(())) => (None, None),
            Ok(Err(message)) => (None, Some(message)),
            Err(fault) => (Some((fault.kind, fault.detail.code.to_owned())), None),
        };
        Run {
            output: String::from_utf8(output).unwrap(),
            fault,
            failure,
        }
    })
}

fn run(source: &str, allow: &[&str]) -> Run {
    run_with(source, allow, Budget::default())
}

fn codes(source: &str) -> Vec<&'static str> {
    with_large_stack(|| {
        analyse(source)
            .err()
            .unwrap_or_default()
            .iter()
            .map(|problem| problem.code)
            .collect()
    })
}

fn examples() -> Vec<PathBuf> {
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../examples");
    let mut files: Vec<_> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "sqn"))
        .collect();
    files.sort();
    files
}

#[test]
fn examples_check_format_and_pass_their_tests() {
    let files = examples();
    assert_eq!(files.len(), 10);
    for file in files {
        let source = fs::read_to_string(&file).unwrap();
        with_large_stack(|| {
            let program =
                analyse(&source).unwrap_or_else(|problems| panic!("{file:?} {problems:#?}"));
            assert_eq!(format::format(&program), source, "{file:?}");
            assert!(program.tests().count() > 0, "{file:?}");
            for test in program.tests() {
                let mut output = Vec::new();
                let gateway = Gateway::new(Capabilities::new(), None);
                Interpreter::new(&program, gateway, Budget::default(), &mut output)
                    .run_test(test)
                    .unwrap_or_else(|fault| panic!("{file:?} {}: {}", test.name, fault.detail));
            }
        });
    }
}

#[test]
fn formatting_is_stable_and_keeps_meaning() {
    let source = "// top\nfn main() {\n  // why\n  let x = (1 + 2) * -3 - (4 - 5)\n\n\n  if x > 1 && !(x == 2 || x == 3) { print(f\"{{{x}}} \\\"q\\\"\") } else if x < 0 { print(x) }\n // end\n}\n";
    let once = format::format(&parser::parse(source).unwrap());
    let twice = format::format(&parser::parse(&once).unwrap());
    assert_eq!(once, twice);
    assert!(once.contains("(1 + 2) * -3 - (4 - 5)"));
    assert!(once.contains("// why") && once.contains("// end") && once.contains("// top"));
    assert_eq!(run(source, &[]).output, run(&once, &[]).output);
    assert_eq!(run(source, &[]).output, "-8\n");
}

#[test]
fn undeclared_access_is_rejected_before_running() {
    assert_eq!(codes("fn main() { let _ = fs.read(\"a\") }"), ["P101"]);
    assert_eq!(codes("fn f(p: Text) { let _ = fs.read(p) }"), ["P102"]);
    assert_eq!(
        codes("fn f() uses http.get(\"a.com\") { let _ = http.get(\"https://b.com/x\") }"),
        ["P101"]
    );
    assert_eq!(
        codes("fn low() -> Int uses clock.now { clock.now() }\nfn main() { print(low()) }"),
        ["P101"]
    );
    assert_eq!(codes("test \"t\" { let _ = clock.now() }"), ["P101"]);
}

#[test]
fn permissions_follow_functions_passed_as_values() {
    let named = "fn stamp(x: Int) -> Int uses clock.now { x + clock.now() }\nfn main() { print([1].map(stamp)) }";
    assert_eq!(codes(named), ["P101"]);
    let hidden = "fn apply(f: fn(Int) -> Int) -> Int { f(1) }\nfn main() uses clock.now { print(apply(fn(x) { x + clock.now() })) }";
    assert_eq!(codes(hidden), ["T100"]);
    let declared = "fn apply(f: fn(Int) -> Int uses clock.now) -> Int uses clock.now { f(1) }\nfn main() uses clock.now { print(apply(fn(x) { x + clock.now() - clock.now() })) }";
    assert_eq!(codes(declared), Vec::<&str>::new());
    let stored = "record Job { work: fn() -> Int }\nfn main() uses clock.now { let job = Job(work: fn() { clock.now() })\nprint(job.work()) }";
    assert_eq!(codes(stored), ["T100"]);
}

#[test]
fn nothing_runs_unless_every_permission_is_granted() {
    let source = "fn main() uses clock.now { print(\"started\")\nprint(clock.now() > 0) }";
    let refused = run(source, &[]);
    assert_eq!(refused.output, "");
    assert_eq!(
        refused.fault.unwrap(),
        (FaultKind::Permission, "P200".into())
    );
    assert_eq!(run(source, &["clock.now"]).output, "started\ntrue\n");
}

#[test]
fn files_outside_the_scope_are_blocked_even_through_links() {
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path().canonicalize().unwrap();
    fs::create_dir(root.join("open")).unwrap();
    fs::write(root.join("open/a.txt"), "fine").unwrap();
    fs::write(root.join("secret.txt"), "secret").unwrap();
    std::os::unix::fs::symlink(root.join("secret.txt"), root.join("open/link")).unwrap();
    std::os::unix::fs::symlink(&root, root.join("open/up")).unwrap();
    std::os::unix::fs::symlink(root.join("new.txt"), root.join("open/dangling")).unwrap();
    let scope = root.join("open").display().to_string();
    let read = format!("fs.read(\"{scope}\")");
    let write = format!("fs.write(\"{scope}\")");
    let delete = format!("fs.delete(\"{scope}\")");
    let program = |action: &str, path: &str| {
        format!(
            "fn main() -> Result<Unit, Text> uses {read}, {write}, {delete} {{ let p = \"{}\"\nlet q = p + \"\"\n{action}\nOk(()) }}",
            root.join(path).display()
        )
    };
    let all = [read.as_str(), write.as_str(), delete.as_str()];
    assert_eq!(
        run(&program("print(fs.read(q)?)", "open/a.txt"), &all).output,
        "fine\n"
    );
    for path in ["secret.txt", "open/link", "open/up/secret.txt"] {
        let blocked = run(&program("print(fs.read(q)?)", path), &all);
        assert_eq!(blocked.fault.unwrap().1, "P201", "{path}");
        assert_eq!(blocked.output, "");
    }
    let dangling = run(&program("fs.write(q, \"x\")?", "open/dangling"), &all);
    assert!(dangling.fault.is_some() || dangling.failure.is_some());
    assert!(!root.join("new.txt").exists());
    let through = run(&program("fs.delete(q)?", "open/up/secret.txt"), &all);
    assert_eq!(through.fault.unwrap().1, "P201");
    assert!(root.join("secret.txt").exists());
    assert!(
        run(&program("fs.delete(q)?", "open/link"), &all)
            .fault
            .is_none()
    );
    assert!(root.join("secret.txt").exists());
}

#[test]
fn web_calls_stay_inside_the_scope_and_ignore_redirects() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
        let mut seen = Vec::new();
        for _ in 0..2 {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buffer = [0; 2048];
            let size = stream.read(&mut buffer).unwrap();
            let line = String::from_utf8_lossy(&buffer[..size])
                .lines()
                .next()
                .unwrap()
                .to_owned();
            let reply = if line.contains("moved") {
                "HTTP/1.1 302 Found\r\nLocation: /secret\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            } else {
                "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nhi"
            };
            stream.write_all(reply.as_bytes()).unwrap();
            seen.push(line);
        }
        seen
    });
    let scope = format!("http.get(\"127.0.0.1:{port}/open\")");
    let program = |path: &str| {
        format!(
            "fn main() -> Result<Unit, Text> uses {scope} {{ let path = \"{path}\"\nprint(http.get(f\"http://127.0.0.1:{port}/{{path}}\")?)\nOk(()) }}"
        )
    };
    for path in [
        "secret",
        "open/../secret",
        "open/%2e%2e/secret",
        "opened",
        "open%2f..%2fsecret",
    ] {
        assert_eq!(
            run(&program(path), &[&scope]).fault.unwrap().1,
            "P201",
            "{path}"
        );
    }
    assert_eq!(run(&program("open/a"), &[&scope]).output, "hi\n");
    assert_eq!(
        run(&program("open/moved"), &[&scope]).failure.unwrap(),
        "status 302"
    );
    assert_eq!(
        server.join().unwrap(),
        ["GET /open/a HTTP/1.1", "GET /open/moved HTTP/1.1"]
    );
}

#[test]
fn runaway_programs_are_stopped() {
    let small = Budget {
        steps: 200_000,
        time: Duration::from_secs(5),
    };
    for (source, code) in [
        ("fn main() { while true {} }", "B100"),
        (
            "fn f(x: Int) -> Int { f(x + 1) }\nfn main() { print(f(0)) }",
            "B103",
        ),
        (
            "fn main() { var t = \"xxxxxxxxxxxxxxxx\"\nwhile true { t = t + t } }",
            "B1",
        ),
    ] {
        let (kind, found) = run_with(source, &[], small).fault.unwrap();
        assert_eq!(kind, FaultKind::Budget);
        assert!(found.starts_with(code), "{source}: {found}");
    }
    let timed = Budget {
        steps: u64::MAX,
        time: Duration::from_millis(50),
    };
    assert_eq!(
        run_with("fn main() { while true {} }", &[], timed)
            .fault
            .unwrap()
            .1,
        "B101"
    );
}

#[test]
fn deeply_nested_source_is_refused_without_crashing() {
    for source in [
        format!(
            "fn main() {{ print({}1{}) }}",
            "(".repeat(5000),
            ")".repeat(5000)
        ),
        format!("fn main() {{ print(1{}) }}", " + 1".repeat(5000)),
        format!("fn main() {{ print({}1) }}", "-".repeat(5000)),
        format!("fn main() {{ print(\"a\"{}) }}", ".trim()".repeat(5000)),
        format!(
            "fn f(x: {}Int{}) {{}}",
            "List<".repeat(5000),
            ">".repeat(5000)
        ),
        format!("fn main() {{ {} }}", "if true { ".repeat(5000)),
        format!(
            "fn main() {{ if true {{}} {} }}",
            "else if true {} ".repeat(5000)
        ),
    ] {
        assert!(codes(&source).contains(&"S103"), "{}", &source[..40]);
    }
}

#[test]
fn matches_must_cover_every_case() {
    let source = "enum Shape { Dot, Box(Option<Int>) }\nfn f(s: Shape) -> Int { match s { Shape.Dot => 0\nShape.Box(Some(n)) => n } }";
    let problems = analyse(source).err().unwrap();
    assert_eq!(problems[0].code, "M100");
    assert!(problems[0].message.contains("Shape.Box(None)"));
    assert_eq!(
        codes("enum E { A, B }\nfn f(e: E) -> Int { match e { A => 1 } }"),
        ["M101"]
    );
}

#[test]
fn common_mistakes_are_caught() {
    for (source, code) in [
        ("fn main() { let x = 1\nx = 2 }", "N104"),
        ("fn main() { let x = 1\nlet x = 2 }", "N103"),
        ("fn main() { print(y) }", "N100"),
        ("fn main() { print(1 + \"a\") }", "T100"),
        ("fn main() { print([1].size()) }", "N107"),
        (
            "fn f() -> Result<Unit, Text> { Ok(()) }\nfn main() { f() }",
            "T102",
        ),
        ("fn f() -> Int { json.parse(\"1\")?\n1 }", "T107"),
        (
            "fn main() { var n = 0\nlet _ = [1].map(fn(x) { n = x\nx }) }",
            "N105",
        ),
        ("fn main() { return\nprint(1) }", "T108"),
        ("record P { x: Int }\nfn main() { print(P(y: 1)) }", "N107"),
        ("fn main() { let f = fn(x) { x.len() } }", "T103"),
        ("fn main() uses fs.read(\"../x\") {}", "P100"),
        ("def main() {}", "S101"),
        ("fn main() { print('a') }", "S004"),
    ] {
        assert!(
            codes(source).contains(&code),
            "{source}: {:?}",
            codes(source)
        );
    }
}

#[test]
fn values_behave() {
    let source = r#"
fn half(n: Int) -> Result<Int, Text> {
    if n % 2 == 1 {
        return Err(f"{n} is odd")
    }
    Ok(n / 2)
}

fn main() -> Result<Unit, Text> {
    let add = 10
    print([3, 1, 2].sort().map(fn(x) { x + add }).filter(fn(x) { x != 12 }))
    print("a,b".split(",").reverse().join("-"))
    print("héllo".slice(1, 3) + "héllo".len().to_text())
    print(7.0 / 2.0)
    var found = 0
    for n in [1, 2, 3, 4] {
        if n == 2 { continue }
        if n == 4 { break }
        found = found + n
    }
    print(found)
    print(map.empty().set("k", [Some(1), None]))
    print(half(8)?)
    print(half(3)?)
    Ok(())
}
"#;
    let result = run(source, &[]);
    assert_eq!(
        result.output,
        "[11, 13]\nb-a\nél5\n3.5\n4\n{\"k\": [Some(1), None]}\n4\n"
    );
    assert_eq!(result.failure.unwrap(), "3 is odd");
    assert_eq!(
        run("fn main() { print(1 / 0) }", &[]).fault.unwrap().1,
        "R102"
    );
    assert_eq!(
        run("fn main() { print(9223372036854775807 + 1) }", &[])
            .fault
            .unwrap()
            .1,
        "R106"
    );
}

#[test]
fn diffs_report_gained_and_lost_access() {
    let old = "fn a() uses fs.read(\"data\") {}";
    let new = "fn a() uses fs.read(\"data/in\"), fs.delete(\"data\") {}\nfn b() uses fs.read(\"data\") {}";
    let diff = compare("a.sqn", Some(old), Some(new));
    assert_eq!(diff.gained.len(), 1);
    assert_eq!(diff.gained[0].meaning, "delete files under data");
    assert_eq!(diff.gained[0].functions, ["a"]);
    assert!(diff.lost.is_empty());
    assert_eq!(compare("a.sqn", Some(new), None).lost.len(), 2);
    assert_eq!(compare("a.sqn", None, Some(old)).gained.len(), 1);
    assert_eq!(compare("a.sqn", Some("broken"), Some(old)).gained.len(), 1);
    assert_eq!(
        compare("a.sqn", Some(old), Some("broken")).problems.len(),
        1
    );
}
