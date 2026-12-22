use sequin_lang::{server, with_large_stack};
use serde_json::{Value, json};
use std::io::Cursor;

const LIB: &str = "// Counts things.\nfn count(items: List<Text>) -> Int uses clock.now {\n    clock.now() + items.len()\n}\n\nenum Level {\n    Low\n    High(Int)\n}\n";

fn talk(messages: &[Value]) -> Vec<Value> {
    let mut input = Vec::new();
    for message in messages {
        let body = message.to_string();
        input.extend(format!("Content-Length: {}\r\n\r\n{body}", body.len()).bytes());
    }
    let output = with_large_stack(move || {
        let mut output = Vec::new();
        server::serve(Cursor::new(input), &mut output).unwrap();
        output
    });
    let mut rest = output.as_slice();
    let mut replies = Vec::new();
    while !rest.is_empty() {
        let end = rest.windows(4).position(|at| at == b"\r\n\r\n").unwrap();
        let head = std::str::from_utf8(&rest[..end]).unwrap();
        let length: usize = head.split(": ").nth(1).unwrap().parse().unwrap();
        let body = &rest[end + 4..end + 4 + length];
        replies.push(serde_json::from_slice(body).unwrap());
        rest = &rest[end + 4 + length..];
    }
    replies
}

fn open(name: &str, text: &str) -> Value {
    json!({ "jsonrpc": "2.0", "method": "textDocument/didOpen", "params": {
        "textDocument": { "uri": format!("file:///p/{name}"), "languageId": "sequin", "version": 1, "text": text }
    }})
}

fn ask(method: &str, marked: &str) -> Value {
    let at = marked.find('^').unwrap();
    let text = marked.replacen('^', "", 1);
    let line = marked[..at].matches('\n').count();
    let start = marked[..at].rfind('\n').map_or(0, |found| found + 1);
    let character = marked[start..at].encode_utf16().count();
    let request = json!({ "jsonrpc": "2.0", "id": 7, "method": format!("textDocument/{method}"), "params": {
        "textDocument": { "uri": "file:///p/main.sqn" },
        "position": { "line": line, "character": character }
    }});
    talk(&[open("lib.sqn", LIB), open("main.sqn", &text), request])
        .into_iter()
        .find(|reply| reply["id"] == 7)
        .unwrap()["result"]
        .clone()
}

fn suggestions(marked: &str) -> Vec<String> {
    ask("completion", marked)
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["label"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn suggestions_follow_the_types() {
    let has = |marked: &str, wanted: &[&str], unwanted: &[&str]| {
        let found = suggestions(marked);
        for name in wanted {
            assert!(
                found.iter().any(|label| label == name),
                "{marked}\n{found:?}"
            );
        }
        for name in unwanted {
            assert!(
                !found.iter().any(|label| label == name),
                "{marked}\n{found:?}"
            );
        }
    };
    has(
        "fn main() {\n    let word = \"x\"\n    print(word.^)\n}",
        &["trim", "len"],
        &["push", "word"],
    );
    has(
        "fn main() {\n    let words = [\"é😀\"]\n    print(\"é😀\") \n    words.pu^\n}",
        &["push", "map"],
        &["trim"],
    );
    has(
        "fn main() {\n    for w in [\"a\"].map(fn(t) { t.^ }) {}\n}",
        &["upper"],
        &["push"],
    );
    has(
        "record Item {\n    name: Text\n}\nfn f(item: Item) -> Text {\n    item.^\n}",
        &["name"],
        &["len"],
    );
    has(
        "record Item {\n    name: Text\n}\nfn f() -> Item {\n    Item(^)\n}",
        &["name: ", "print"],
        &[],
    );
    has(
        "import { Level } from \"lib.sqn\"\nfn f() -> Level {\n    Level.^\n}",
        &["Low", "High"],
        &["count"],
    );
    has(
        "import { co^ } from \"lib.sqn\"",
        &["count", "Level"],
        &["print"],
    );
    has(
        "fn main() {\n    fs.^\n}",
        &["read", "write"],
        &["get", "len"],
    );
    has(
        "fn main() {\n    let total = 1\n    to^\n}",
        &["total", "main", "print", "match", "json"],
        &["record"],
    );
    has("fn f(a: Te^) {}", &["Text", "List"], &["print"]);
    has("fn f() uses ^ {}", &["fs.read", "clock.now"], &["print"]);
    has("fn f() uses fs.^ {}", &["read", "delete"], &["now", "get"]);
    has("re^", &["record", "enum", "test"], &["print"]);
    assert!(suggestions("fn main() {\n    print(\"wo^\")\n}").is_empty());
    assert!(suggestions("// wo^\nfn main() {}").is_empty());
    assert!(suggestions("fn main() {\n    nothing.^\n}").is_empty());
}

#[test]
fn suggestions_survive_an_unfinished_file() {
    let broken = "fn helper() {}\nfn main() {\n    he\n}\nfn (";
    let whole = "fn helper() {}\nfn main() {}\n";
    let uri = json!({ "uri": "file:///p/main.sqn" });
    let first = [open("main.sqn", whole)];
    assert_eq!(talk(&first)[0]["params"]["diagnostics"], json!([]));
    let replies = talk(&[
        open("main.sqn", whole),
        json!({ "method": "textDocument/didChange", "params": { "textDocument": uri, "contentChanges": [{ "text": broken }] } }),
        json!({ "id": 7, "method": "textDocument/completion", "params": { "textDocument": uri, "position": { "line": 2, "character": 6 } } }),
    ]);
    let answer = replies.iter().find(|reply| reply["id"] == 7).unwrap();
    let labels = answer["result"].to_string();
    assert!(labels.contains("\"print\"") && labels.contains("\"match\""));
}

#[test]
fn problems_are_shown_where_they_are() {
    let main = "import { count } from \"lib.sqn\"\nfn main() {\n    print(\"😀\" + count([]))\n}\n";
    let last = |replies: &[Value], name: &str| {
        let uri = format!("file:///p/{name}");
        replies
            .iter()
            .rfind(|reply| reply["params"]["uri"] == uri)
            .unwrap()["params"]["diagnostics"]
            .clone()
    };
    let found = last(
        &talk(&[open("lib.sqn", LIB), open("main.sqn", main)]),
        "main.sqn",
    );
    let codes: Vec<_> = found
        .as_array()
        .unwrap()
        .iter()
        .map(|one| one["code"].clone())
        .collect();
    assert!(
        codes.contains(&json!("P101")) && codes.contains(&json!("T100")),
        "{found:#}"
    );
    let access = found
        .as_array()
        .unwrap()
        .iter()
        .find(|one| one["code"] == "P101")
        .unwrap();
    assert_eq!(
        access["range"],
        json!({ "start": { "line": 2, "character": 17 }, "end": { "line": 2, "character": 22 } })
    );
    assert!(access["message"].as_str().unwrap().contains("Fix: "));
    let broken = "fn count(items: List<Text>) -> Int {\n    clock.now()\n}\n";
    let found = last(
        &talk(&[open("lib.sqn", broken), open("main.sqn", main)]),
        "main.sqn",
    );
    let text = found.to_string();
    assert!(text.contains("in /p/lib.sqn, line 2"), "{text}");
}

#[test]
fn names_can_be_explained_and_found() {
    let main = "import { count } from \"lib.sqn\"\nfn main() uses clock.now {\n    let total = COUNT([\"a\"])\n    print(TOTAL)\n}\n";
    let on = |word: &str| {
        main.replacen(
            &word.to_uppercase(),
            &format!("{}^{}", &word[..1], &word[1..]),
            1,
        )
        .replace("COUNT", "count")
        .replace("TOTAL", "total")
    };
    let hover = ask("hover", &on("count")).to_string();
    assert!(
        hover.contains("fn count(items: List<Text>) -> Int uses clock.now"),
        "{hover}"
    );
    assert!(hover.contains("Counts things.") && hover.contains("can read the current time"));
    assert!(
        ask("hover", &on("total"))
            .to_string()
            .contains("total: Int")
    );
    let builtin = ask("hover", "fn main() {\n    let _ = fs.re^ad(\"a\")\n}").to_string();
    assert!(builtin.contains("Result<Text, Text>") && builtin.contains("Needs `fs.read`"));
    let found = ask("definition", &on("count"));
    assert_eq!(found["uri"], "file:///p/lib.sqn");
    assert_eq!(
        found["range"]["start"],
        json!({ "line": 1, "character": 3 })
    );
    let found = ask("definition", &on("total"));
    assert_eq!(
        found["range"]["start"],
        json!({ "line": 2, "character": 8 })
    );
    let path = "import { count } from \"li^b.sqn\"\n";
    assert_eq!(ask("definition", path)["uri"], "file:///p/lib.sqn");
}

#[test]
fn files_are_formatted_and_outlined() {
    let edits = ask("formatting", "fn main(){^print(1)}");
    assert_eq!(edits[0]["newText"], "fn main() {\n    print(1)\n}\n");
    assert_eq!(ask("formatting", "fn main() {^}\n"), json!([]));
    assert_eq!(ask("formatting", "fn main( {^"), Value::Null);
    let symbols = ask("documentSymbol", "record A {^}\nfn b() {}\ntest \"c\" {}\n");
    let names: Vec<_> = symbols
        .as_array()
        .unwrap()
        .iter()
        .map(|one| one["name"].clone())
        .collect();
    assert_eq!(names, ["A", "b", "test c"]);
}

#[test]
fn odd_messages_do_not_stop_the_server() {
    let replies = talk(&[
        json!({ "id": 1, "method": "initialize", "params": {} }),
        json!({ "id": 2, "method": "workspace/unknown", "params": {} }),
        json!([1, 2]),
        json!({ "id": 3, "method": "textDocument/hover", "params": { "textDocument": { "uri": "file:///gone.sqn" } } }),
        json!({ "id": 4, "method": "shutdown" }),
        json!({ "method": "exit" }),
        json!({ "id": 5, "method": "initialize" }),
    ]);
    assert_eq!(replies[0]["result"]["capabilities"]["hoverProvider"], true);
    assert_eq!(replies[1]["error"]["code"], -32601);
    assert_eq!(
        replies[2],
        json!({ "jsonrpc": "2.0", "id": 3, "result": null })
    );
    assert_eq!(replies[3]["id"], 4);
    assert_eq!(replies.len(), 4);
}
