use crate::ast::{Item, ItemKind};
use crate::capability::ACTIONS;
use crate::checker::{self, MODULES, Note};
use crate::diagnostic::{Diagnostic, Span};
use crate::lexer::KEYWORDS;
use crate::project::{self, Project, tidy};
use crate::{format, parser};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, Read, Write};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use url::Url;

const MAX_MESSAGE: usize = 64 * 1024 * 1024;
const MARKER: &str = "sequin_wants_to_know";
const SHOWN_OPTIONS: usize = 12;

const BUILT_IN: [(&str, &str); 30] = [
    ("fs.read", "fn(path: Text) -> Result<Text, Text>"),
    ("fs.list", "fn(folder: Text) -> Result<List<Text>, Text>"),
    (
        "fs.write",
        "fn(path: Text, text: Text) -> Result<Unit, Text>",
    ),
    ("fs.delete", "fn(path: Text) -> Result<Unit, Text>"),
    ("http.get", "fn(address: Text) -> Result<Text, Text>"),
    (
        "http.post",
        "fn(address: Text, body: Text) -> Result<Text, Text>",
    ),
    ("env.read", "fn(name: Text) -> Option<Text>"),
    ("clock.now", "fn() -> Int"),
    ("random.int", "fn(low: Int, high: Int) -> Int"),
    ("json.parse", "fn(text: Text) -> Result<Json, Text>"),
    ("json.quote", "fn(text: Text) -> Text"),
    ("map.empty", "fn() -> Map<T>"),
    (
        "fs.append",
        "fn(path: Text, text: Text) -> Result<Unit, Text>",
    ),
    ("fs.exists", "fn(path: Text) -> Bool"),
    ("fs.make_folder", "fn(path: Text) -> Result<Unit, Text>"),
    ("fs.copy", "fn(from: Text, to: Text) -> Result<Unit, Text>"),
    ("fs.move", "fn(from: Text, to: Text) -> Result<Unit, Text>"),
    (
        "http.request",
        "fn(method: Text, address: Text, headers: Map<Text>, secrets: Map<Secret>, body: Text) -> Result<Response, Text>",
    ),
    ("env.secret", "fn(name: Text) -> Option<Secret>"),
    ("clock.today", "fn() -> Date"),
    ("json.from", "fn(value: T) -> Json"),
    ("dates.parse", "fn(text: Text) -> Result<Date, Text>"),
    ("dates.from_seconds", "fn(seconds: Int) -> Date"),
    (
        "csv.parse",
        "fn(text: Text) -> Result<List<List<Text>>, Text>",
    ),
    ("csv.write", "fn(rows: List<List<Text>>) -> Text"),
    (
        "ai.ask",
        "fn(model: Text, question: Text) -> Result<Text, Text>",
    ),
    (
        "tools.call",
        "fn(tool: Text, input: Json) -> Result<Json, Text>",
    ),
    ("progress.load", "fn(key: Text) -> Option<Json>"),
    (
        "progress.store",
        "fn(key: Text, value: Json) -> Result<Unit, Text>",
    ),
    ("print", "fn(value: T)"),
];

struct Document {
    path: String,
    text: String,
    names: BTreeSet<String>,
}

struct Analysis {
    project: Option<Project>,
    problems: Vec<Diagnostic>,
    notes: Vec<Note>,
}

struct Word {
    text: String,
    start: usize,
    before: String,
    owner: Option<String>,
    after_dot: bool,
}

#[derive(Default)]
struct Server {
    documents: BTreeMap<String, Document>,
    changed: bool,
    stopping: bool,
}

pub fn serve(input: impl BufRead + Send + 'static, output: &mut dyn Write) -> Result<(), String> {
    let (sender, messages) = channel();
    std::thread::spawn(move || {
        let mut input = input;
        while let Some(message) = receive(&mut input) {
            if sender.send(message).is_err() {
                break;
            }
        }
    });
    let mut server = Server::default();
    while let Some(message) = server.next(&messages, output)? {
        let method = message["method"].as_str().unwrap_or_default();
        if method == "exit" {
            break;
        }
        let answer = server.handle(method, &message["params"]);
        if let Some(id) = message.get("id").filter(|_| !method.is_empty()) {
            let mut reply = json!({ "jsonrpc": "2.0", "id": id });
            match answer {
                Some(result) => reply["result"] = result,
                None => {
                    reply["error"] = json!({ "code": -32601, "message": "not supported" });
                }
            }
            send(output, &reply)?;
        }
    }
    Ok(())
}

fn receive(input: &mut impl BufRead) -> Option<Value> {
    let mut length = None;
    loop {
        let mut line = String::new();
        if input.by_ref().take(4096).read_line(&mut line).ok()? == 0 {
            return None;
        }
        let line = line.trim();
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            length = value.trim().parse::<usize>().ok();
        }
    }
    let length = length.filter(|length| *length <= MAX_MESSAGE)?;
    let mut body = vec![0; length];
    input.read_exact(&mut body).ok()?;
    Some(serde_json::from_slice(&body).unwrap_or(Value::Null))
}

fn send(output: &mut dyn Write, message: &Value) -> Result<(), String> {
    let body = message.to_string();
    write!(output, "Content-Length: {}\r\n\r\n{body}", body.len())
        .and_then(|()| output.flush())
        .map_err(|error| error.to_string())
}

impl Server {
    fn next(
        &mut self,
        messages: &Receiver<Value>,
        output: &mut dyn Write,
    ) -> Result<Option<Value>, String> {
        if self.changed {
            match messages.try_recv() {
                Ok(message) => return Ok(Some(message)),
                Err(TryRecvError::Disconnected | TryRecvError::Empty) => {
                    self.changed = false;
                    self.publish(output)?;
                }
            }
        }
        Ok(messages.recv().ok())
    }

    fn handle(&mut self, method: &str, params: &Value) -> Option<Value> {
        let uri = params["textDocument"]["uri"].as_str().unwrap_or_default();
        match method {
            "initialize" => Some(json!({
                "capabilities": {
                    "textDocumentSync": { "openClose": true, "change": 1 },
                    "completionProvider": { "triggerCharacters": ["."] },
                    "hoverProvider": true,
                    "definitionProvider": true,
                    "documentFormattingProvider": true,
                    "documentSymbolProvider": true
                },
                "serverInfo": { "name": "sequin", "version": env!("CARGO_PKG_VERSION") }
            })),
            "shutdown" => {
                self.stopping = true;
                Some(Value::Null)
            }
            _ if self.stopping => None,
            "textDocument/didOpen" => {
                self.keep(uri, params["textDocument"]["text"].as_str());
                None
            }
            "textDocument/didChange" => {
                let text = params["contentChanges"]
                    .as_array()
                    .and_then(|changes| changes.last())
                    .and_then(|change| change["text"].as_str());
                self.keep(uri, text);
                None
            }
            "textDocument/didClose" => {
                self.documents.remove(uri);
                self.changed = true;
                None
            }
            "workspace/didChangeWatchedFiles" => {
                self.changed = true;
                None
            }
            "textDocument/completion" => Some(self.complete(uri, &params["position"])),
            "textDocument/hover" => Some(self.hover(uri, &params["position"]).unwrap_or_default()),
            "textDocument/definition" => {
                Some(self.define(uri, &params["position"]).unwrap_or_default())
            }
            "textDocument/formatting" => Some(self.reformat(uri).unwrap_or_default()),
            "textDocument/documentSymbol" => Some(self.outline(uri).unwrap_or_else(|| json!([]))),
            _ => None,
        }
    }

    fn keep(&mut self, uri: &str, text: Option<&str>) {
        let Some(text) = text else { return };
        let names = self
            .documents
            .remove(uri)
            .map(|document| document.names)
            .unwrap_or_default();
        self.documents.insert(
            uri.to_owned(),
            Document {
                path: path_of(uri),
                text: text.to_owned(),
                names,
            },
        );
        self.changed = true;
    }

    fn analyse(&self, path: &str, text: &str) -> Analysis {
        let mut read = |wanted: &str| {
            if wanted == path {
                return Ok(Some(text.to_owned()));
            }
            if let Some(open) = self.documents.values().find(|open| open.path == wanted) {
                return Ok(Some(open.text.clone()));
            }
            match std::fs::read_to_string(wanted) {
                Ok(source) => Ok(Some(source)),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
                Err(error) => Err(error.to_string()),
            }
        };
        match project::load(path, &mut read) {
            Ok(project) => {
                let (problems, notes, _) = checker::inspect(&project);
                Analysis {
                    project: Some(project),
                    problems,
                    notes,
                }
            }
            Err(problems) => Analysis {
                project: None,
                problems,
                notes: Vec::new(),
            },
        }
    }

    fn publish(&mut self, output: &mut dyn Write) -> Result<(), String> {
        let mut found = Vec::new();
        for (uri, document) in &self.documents {
            let analysis = self.analyse(&document.path, &document.text);
            let problems: Vec<_> = analysis
                .problems
                .iter()
                .map(|problem| shown(problem, &document.text))
                .collect();
            let names = analysis
                .project
                .map(|project| project.scopes()[0].names().collect::<BTreeSet<_>>());
            found.push((uri.clone(), problems, names));
        }
        for (uri, problems, names) in found {
            if let (Some(document), Some(names)) = (self.documents.get_mut(&uri), names) {
                document.names = names;
            }
            send(
                output,
                &json!({
                    "jsonrpc": "2.0",
                    "method": "textDocument/publishDiagnostics",
                    "params": { "uri": uri, "diagnostics": problems }
                }),
            )?;
        }
        Ok(())
    }

    fn complete(&self, uri: &str, position: &Value) -> Value {
        let Some(document) = self.documents.get(uri) else {
            return json!([]);
        };
        let Some((line, word)) = word_at(&document.text, position, true) else {
            return json!([]);
        };
        if word.before.contains("//")
            || word.before.matches('"').count() % 2 == 1 && !inside_value(&word.before)
        {
            return json!([]);
        }
        let uses = word
            .before
            .rsplit_once("uses ")
            .is_some_and(|(_, rest)| rest.trim().is_empty() || rest.trim_end().ends_with(','));
        if uses {
            return items(ACTIONS.map(|action| (action.to_owned(), 3)));
        }
        let mut lines: Vec<String> = document.text.split('\n').map(str::to_owned).collect();
        let current: Vec<char> = lines[line].chars().collect();
        let end = word.start + word.text.chars().count();
        lines[line] = format!(
            "{}{MARKER}{}",
            current[..word.start].iter().collect::<String>(),
            current[end..].iter().collect::<String>()
        );
        let analysis = self.analyse(&document.path, &lines.join("\n"));
        let asked = analysis
            .problems
            .iter()
            .find(|problem| problem.file.is_none() && problem.message.contains(MARKER));
        let Some(asked) = asked else {
            if word.after_dot || analysis.project.is_some() {
                return json!([]);
            }
            return items(self.everything(document));
        };
        if let Some(owner) = word.owner.as_ref().filter(|_| word.after_dot) {
            return items(asked.options.iter().filter_map(
                |option| match option.rsplit_once('.') {
                    Some((found, member)) if found == owner => Some((member.to_owned(), 3)),
                    Some(_) => None,
                    None => Some(match option.strip_suffix("()") {
                        Some(method) => (method.to_owned(), 2),
                        None => (option.clone(), 5),
                    }),
                },
            ));
        }
        if word.after_dot {
            return items(
                asked
                    .options
                    .iter()
                    .map(|option| (option.trim_end_matches("()").to_owned(), 2)),
            );
        }
        let mut found: Vec<(String, u8)> = asked
            .options
            .iter()
            .filter(|option| *option != MARKER)
            .map(|option| (option.clone(), kind_of(option, analysis.project.as_ref())))
            .collect();
        if asked.options.iter().any(|option| option == "print") {
            let fields = analysis
                .problems
                .iter()
                .filter(|problem| problem.span == asked.span)
                .flat_map(|problem| &problem.options)
                .filter_map(|option| option.strip_suffix(" ..."))
                .map(|field| (format!("{field} "), 5));
            found.splice(0..0, fields);
            found.extend(words());
        }
        items(found)
    }

    fn everything(&self, document: &Document) -> Vec<(String, u8)> {
        let mut found: Vec<_> = document
            .names
            .iter()
            .map(|name| (name.clone(), 3))
            .collect();
        found.extend(MODULES.map(|module| (module.to_owned(), 9)));
        found.push(("print".to_owned(), 3));
        found.extend(words());
        found
    }

    fn hover(&self, uri: &str, position: &Value) -> Option<Value> {
        let document = self.documents.get(uri)?;
        let (line, word) = word_at(&document.text, position, false)?;
        let show = |code: &str, more: &str| {
            Some(json!({
                "contents": { "kind": "markdown", "value": format!("```sequin\n{code}\n```{more}") }
            }))
        };
        let full = match &word.owner {
            Some(owner) if word.after_dot => format!("{owner}.{}", word.text),
            _ => word.text.clone(),
        };
        if let Some((name, signature)) = BUILT_IN.iter().find(|(name, _)| *name == full) {
            let actions: &[&str] = match *name {
                "fs.list" | "fs.exists" => &["fs.read"],
                "fs.append" | "fs.make_folder" => &["fs.write"],
                "fs.copy" => &["fs.read", "fs.write"],
                "fs.move" => &["fs.read", "fs.delete", "fs.write"],
                "http.request" => &["http.get", "http.post"],
                "env.secret" => &["env.read"],
                "clock.today" => &["clock.now"],
                "progress.load" | "progress.store" => &["progress.keep"],
                other if ACTIONS.contains(&other) => std::slice::from_ref(name),
                _ => &[],
            };
            let needs = if actions.is_empty() {
                String::new()
            } else {
                let joined = if *name == "http.request" {
                    "` or `"
                } else {
                    "`, `"
                };
                format!("\n\nNeeds `{}` in the `uses` list.", actions.join(joined))
            };
            return show(&format!("{name}: {signature}"), &needs);
        }
        let analysis = self.analyse(&document.path, &document.text);
        if !word.after_dot
            && let Some(note) = local(&analysis.notes, line, &word)
        {
            return show(&format!("{}: {}", note.name, note.ty), "");
        }
        let project = analysis.project?;
        let name = if word.after_dot {
            word.owner.as_ref()?
        } else {
            &word.text
        };
        let (_, item) = global(&project, name)?;
        if word.after_dot && !matches!(item.kind, ItemKind::Enum(_)) {
            return None;
        }
        let mut more = String::new();
        if !item.lead.comments.is_empty() {
            more.push_str(&format!("\n\n{}", item.lead.comments.join("\n")));
        }
        if let ItemKind::Function(function) = &item.kind {
            for used in &function.uses {
                more.push_str(&format!("\n- can {}", used.describe()));
            }
        }
        show(&format::signature(&item.kind), &more)
    }

    fn define(&self, uri: &str, position: &Value) -> Option<Value> {
        let document = self.documents.get(uri)?;
        let analysis = self.analyse(&document.path, &document.text);
        let line = usize::try_from(position["line"].as_u64()?).ok()?;
        if let Some(project) = &analysis.project {
            let entry = &project.files[0];
            for (import, target) in entry.program.imports().zip(&entry.imports) {
                let span = import.path_span;
                let on_path = span.line as usize == line + 1
                    && position["character"].as_u64()? + 1 >= u64::from(span.column);
                if on_path {
                    let start = json!({ "line": 0, "character": 0 });
                    return Some(json!({
                        "uri": uri_of(&project.files[*target].path)?,
                        "range": { "start": start, "end": start }
                    }));
                }
            }
        }
        let (line, word) = word_at(&document.text, position, false)?;
        if !word.after_dot
            && let Some(note) = local(&analysis.notes, line, &word)
        {
            return Some(json!({
                "uri": uri,
                "range": name_range(&document.text, note.declared, &note.name)
            }));
        }
        let project = analysis.project?;
        let name = if word.after_dot {
            word.owner.as_ref()?
        } else {
            &word.text
        };
        let (home, item) = global(&project, name)?;
        if home == 0 {
            return Some(json!({
                "uri": uri,
                "range": name_range(&document.text, item.span, name)
            }));
        }
        let path = &project.files[home].path;
        let open = self.documents.iter().find(|(_, open)| open.path == *path);
        let (uri, text) = match open {
            Some((uri, open)) => (uri.clone(), open.text.clone()),
            None => (uri_of(path)?, std::fs::read_to_string(path).ok()?),
        };
        Some(json!({ "uri": uri, "range": name_range(&text, item.span, name) }))
    }

    fn reformat(&self, uri: &str) -> Option<Value> {
        let text = &self.documents.get(uri)?.text;
        let formatted = format::format(&parser::parse(text).ok()?);
        if formatted == *text {
            return Some(json!([]));
        }
        let last = text.split('\n').count();
        Some(json!([{
            "range": {
                "start": { "line": 0, "character": 0 },
                "end": { "line": last, "character": 0 }
            },
            "newText": formatted
        }]))
    }

    fn outline(&self, uri: &str) -> Option<Value> {
        let text = &self.documents.get(uri)?.text;
        let program = parser::parse(text).ok()?;
        let symbols: Vec<_> = program
            .items
            .iter()
            .filter_map(|item| {
                let (name, kind) = match &item.kind {
                    ItemKind::Function(function) => (function.name.clone(), 12),
                    ItemKind::Record(record) => (record.name.clone(), 23),
                    ItemKind::Enum(declared) => (declared.name.clone(), 10),
                    ItemKind::Test(test) => (format!("test {}", test.name), 6),
                    ItemKind::Import(_) => return None,
                };
                let range = name_range(text, item.span, &name);
                Some(json!({
                    "name": name, "kind": kind, "range": range, "selectionRange": range
                }))
            })
            .collect();
        Some(json!(symbols))
    }
}

fn path_of(uri: &str) -> String {
    let path = Url::parse(uri)
        .ok()
        .and_then(|url| url.to_file_path().ok())
        .map(|path| path.to_string_lossy().into_owned());
    tidy(&path.unwrap_or_else(|| "untitled.sqn".to_owned()))
}

fn uri_of(path: &str) -> Option<String> {
    let path = std::path::absolute(path).ok()?;
    Url::from_file_path(path).ok().map(Into::into)
}

fn items(found: impl IntoIterator<Item = (String, u8)>) -> Value {
    let mut seen = BTreeSet::new();
    let mut list = Vec::new();
    for (label, kind) in found {
        if seen.insert(label.clone()) {
            list.push(json!({ "label": label, "kind": kind }));
        }
    }
    json!(list)
}

fn words() -> impl Iterator<Item = (String, u8)> {
    const ELSEWHERE: [&str; 6] = ["import", "uses", "record", "enum", "test", "_"];
    KEYWORDS
        .into_iter()
        .filter(|word| !ELSEWHERE.contains(word))
        .map(|word| (word.to_owned(), 14))
        .chain(["Some", "None", "Ok", "Err"].map(|word| (word.to_owned(), 20)))
}

fn kind_of(name: &str, project: Option<&Project>) -> u8 {
    if KEYWORDS.contains(&name) {
        return 14;
    }
    if MODULES.contains(&name) {
        return 9;
    }
    match project
        .and_then(|project| global(project, name))
        .map(|(_, item)| &item.kind)
    {
        Some(ItemKind::Function(_)) => 3,
        Some(ItemKind::Record(_)) => 22,
        Some(ItemKind::Enum(_)) => 13,
        _ if name == "print" => 3,
        _ if name.starts_with(|c: char| c.is_ascii_uppercase()) => 7,
        _ => 6,
    }
}

fn local<'a>(notes: &'a [Note], line: usize, word: &Word) -> Option<&'a Note> {
    let here = Span {
        line: u32::try_from(line).ok()? + 1,
        column: u32::try_from(word.start).ok()? + 1,
    };
    let named = |note: &&Note| note.name == word.text;
    notes
        .iter()
        .filter(named)
        .find(|note| note.span == here)
        .or_else(|| {
            notes
                .iter()
                .filter(named)
                .find(|note| note.span == note.declared && note.span.line == here.line)
        })
}

fn global<'a>(project: &'a Project, name: &str) -> Option<(usize, &'a Item)> {
    let scopes = project.scopes();
    let scope = &scopes[0];
    let home = scope
        .functions
        .get(name)
        .map(|(home, _)| *home)
        .or_else(|| scope.records.get(name).map(|(home, _)| *home))
        .or_else(|| scope.enums.get(name).map(|(home, _)| *home))?;
    let item = project.files[home]
        .program
        .items
        .iter()
        .find(|item| item.kind.name() == Some(name))?;
    Some((home, item))
}

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn word_at(text: &str, position: &Value, only_before: bool) -> Option<(usize, Word)> {
    let line = usize::try_from(position["line"].as_u64()?).ok()?;
    let wanted = usize::try_from(position["character"].as_u64()?).ok()?;
    let chars: Vec<char> = text.split('\n').nth(line)?.chars().collect();
    let mut units = 0;
    let cursor = chars
        .iter()
        .position(|c| {
            let here = units >= wanted;
            units += c.len_utf16();
            here
        })
        .unwrap_or(chars.len());
    let mut start = cursor;
    while start > 0 && is_word(chars[start - 1]) {
        start -= 1;
    }
    let mut end = cursor;
    while end < chars.len() && is_word(chars[end]) {
        end += 1;
    }
    if start == end && !only_before {
        return None;
    }
    let after_dot = start > 0 && chars[start - 1] == '.';
    let owner = after_dot.then(|| {
        let stop = start - 1;
        let mut from = stop;
        while from > 0 && is_word(chars[from - 1]) {
            from -= 1;
        }
        let whole = from == 0 || chars[from - 1] != '.';
        chars[from..stop]
            .iter()
            .filter(|_| whole)
            .collect::<String>()
    });
    Some((
        line,
        Word {
            text: chars[start..end].iter().collect(),
            start,
            before: chars[..start].iter().collect(),
            owner: owner.filter(|owner| !owner.is_empty()),
            after_dot,
        },
    ))
}

fn inside_value(before: &str) -> bool {
    let opened = before.rfind('{');
    let template = before.rfind("f\"");
    matches!((opened, template), (Some(open), Some(start)) if open > start && before.rfind('}').is_none_or(|close| close < open))
}

fn units(text: &str, line: u32, column: u32) -> usize {
    text.split('\n')
        .nth(line as usize)
        .map(|line| {
            line.chars()
                .take(column as usize)
                .map(char::len_utf16)
                .sum()
        })
        .unwrap_or_default()
}

fn range(text: &str, line: u32, start: u32, length: u32) -> Value {
    json!({
        "start": { "line": line, "character": units(text, line, start) },
        "end": { "line": line, "character": units(text, line, start + length) }
    })
}

fn name_range(text: &str, span: Span, name: &str) -> Value {
    let line = span.line.saturating_sub(1);
    let chars: Vec<char> = text
        .split('\n')
        .nth(line as usize)
        .unwrap_or_default()
        .chars()
        .collect();
    let wanted: Vec<char> = name.chars().collect();
    let from = span.column.saturating_sub(1) as usize;
    let found = (from..chars.len()).find(|start| {
        chars[*start..].starts_with(&wanted)
            && (*start == 0 || !is_word(chars[start - 1]))
            && chars.get(start + wanted.len()).is_none_or(|c| !is_word(*c))
    });
    match found {
        Some(start) => range(text, line, start as u32, wanted.len() as u32),
        None => range(text, line, from as u32, 1),
    }
}

fn shown(problem: &Diagnostic, text: &str) -> Value {
    let mut message = problem.message.clone();
    let mut place = problem.span;
    if let Some(file) = &problem.file {
        message = format!("in {file}, line {}: {message}", problem.span.line);
        place = Span { line: 1, column: 1 };
    }
    if let Some(fix) = &problem.fix {
        message.push_str(&format!("\nFix: {fix}"));
    }
    if !problem.options.is_empty() {
        let more = problem.options.len().saturating_sub(SHOWN_OPTIONS);
        let options = problem.options[..problem.options.len() - more].join(", ");
        let rest = if more > 0 {
            format!(" and {more} more")
        } else {
            String::new()
        };
        message.push_str(&format!("\nValid here: {options}{rest}"));
    }
    let line = place.line.saturating_sub(1);
    let start = place.column.saturating_sub(1);
    let rest: Vec<char> = text
        .split('\n')
        .nth(line as usize)
        .unwrap_or_default()
        .chars()
        .skip(start as usize)
        .collect();
    let lead = usize::from(rest.first() == Some(&'.'));
    let length = lead + rest[lead..].iter().take_while(|c| is_word(**c)).count();
    json!({
        "range": range(text, line, start, length.max(1) as u32),
        "severity": 1,
        "source": "sequin",
        "code": problem.code,
        "message": message
    })
}
