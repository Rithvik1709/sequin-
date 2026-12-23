# Sequin language guide

A program is one or more `.sqn` files. There are no packages, classes, exceptions, null, semicolons or in-place mutation. A line break ends a statement. Comments use `//` on their own line, above a statement or declaration.

## Example

```
record Item {
    name: Text
    price: Int
}

enum Status {
    Open
    Closed(Text)
}

fn load(path: Text) -> Result<List<Text>, Text> uses fs.read("data") {
    let text = fs.read(path)?
    Ok(text.lines().filter(fn(line) { line.trim() != "" }))
}

fn label(status: Status) -> Text {
    match status {
        Status.Open => "open"
        Status.Closed(reason) => f"closed: {reason}"
    }
}

fn main(args: List<Text>) -> Result<Unit, Text> uses fs.read("data") {
    for line in load("data/items.txt")? {
        print(line)
    }
    Ok(())
}

test "labels a closed status" {
    expect label(Status.Closed("done")) == "closed: done"
}
```

## Rules

- `let` cannot change. `var` can: `var n = 0` then `n = n + 1`. A name cannot be declared twice in one function.
- The last expression in a block is its value. `return` leaves early. `if` and `match` are expressions.
- Conditions are `Bool`. Operators: `+ - * / % == != < <= > >= && || ! ..`. Both sides must have the same type. `==` compares whole values, including records, lists, Options and Results. `Int / Int` drops the fraction.
- Branches are `if a { ... } else if b { ... } else { ... }`. A `match` case can hold a block: `Ok(x) => { ... }`.
- Text uses double quotes, with `\n`, `\t`, `\r`, `\"` and `\\` as escapes. `f"{value}"` inserts values; write `{{` and `}}` for literal braces. `+` joins text.
- Records: `Item(name: "a", price: 1)` with every field named; read with `item.name`. Build a new record to change one.
- Enum variants hold at most one value and are always written `Status.Open`.
- `match` must cover every case. Patterns: literals, `name`, `_`, `Some(x)`, `None`, `Ok(x)`, `Err(e)`, `Status.Closed(x)`.
- `value?` takes the value out of a `Result` or `Option`, or returns the failure from the current function.
- An unused `Result` is an error. Use `let _ = ...` to ignore one on purpose.
- Small functions: `fn(x) { x + 1 }`. They cannot change outer variables. Function types: `fn(Int) -> Text uses clock.now`.
- Loops: `for x in list`, `while condition`, `break`, `continue`. `1..4` is the list `[1, 2, 3]`, so `for i in 0..n` counts.
- Give empty values a type: `var names: List<Text> = []`.
- `main` takes nothing or `List<Text>`, and returns nothing or `Result<Unit, Text>`. Returning `Err(message)` prints the message and exits with code 1.
- Tests have no permissions, so test functions that take data as parameters.

## Several files

```
import { Item, level } from "shared/stock.sqn"
```

- Imports go at the top. The path starts from the folder of the file that has the import, and may use `../`.
- You can import functions, records and enums, but not `main` or tests. Import a type to write its name or match on it.
- Each file has its own names, so two files can both have a private `helper`. A file cannot import a name it also declares.
- Imports do not hide access: a function that calls an imported function must list its permissions under `uses` too.
- `sequin check` also checks imported files. `sequin test` runs only the tests in the files you name.

## Types and methods

- `Unit Bool Int Float Text Json Date Secret Response List<T> Map<T> Option<T> Result<T, E>`. Map keys are always Text.
- Int: `to_text() to_float() abs() pow(n) min(n) max(n)`. Float: `to_text() round() floor() ceil()` (these three give Int), `round_to(places) abs() pow(x) sqrt() min(x) max(x)`.
- Text: `len() split(sep) lines() trim() upper() lower() contains(t) starts_with(t) ends_with(t) replace(old, new) slice(start, end) parse_int() parse_float() chars() index_of(t) repeat(n) pad_start(width, fill) pad_end(width, fill)`. The parse methods and `index_of` return Options.
- Text patterns (regular expressions, with `\\d` for a digit): `matches(p) find_all(p) capture(p) replace_all(p, new)`. `capture` returns an Option with the whole match first, then each group; `new` can use `$1`.
- List: `len() get(i) push(x) concat(list) contains(x) join(sep) map(f) filter(f) fold(start, f) sort() sort_by(f) reverse() slice(start, end) sum() max() min() first() last() find(f) any(f) all(f) unique()`. `get`, `max`, `min`, `first`, `last` and `find` return Options. `push` and the others return a new list.
- Map: `map.empty() len() get(k) set(k, v) remove(k) keys() values()`. `get` returns an Option; `set` returns a new map.
- Option: `is_some() is_none() unwrap_or(x) ok_or(error)`. Result: `is_ok() is_err() unwrap_or(x) map_err(f) ok()`.
- Json: `json.parse(text)` returns `Result<Json, Text>`; then `get(key) as_text() as_int() as_float() as_bool()` return Options, `items()` returns `List<Json>` and `to_text()` returns Text. `json.from(value)` turns records, lists, maps and other data into Json. `json.quote(text)` makes a JSON string.
- Date: `dates.parse("2026-12-23")` returns `Result<Date, Text>`; `dates.from_seconds(n)`. Then `year() month() day() weekday() add_days(n) days_until(date) format("D MMMM YYYY") to_text()`, and `<` or `sort()` to compare. Dates are in UTC.
- CSV: `csv.parse(text)` returns `Result<List<List<Text>>, Text>`; `csv.write(rows)` returns Text.
- `print(value)` prints one value.

## Permissions

A function that reaches outside the program lists what it needs after `uses`. Its callers must list it too, up to `main`. Ask for the narrowest target that works. Separate several with commas: `uses fs.read("in"), fs.write("out")`.

| Permission | Call | Returns |
|---|---|---|
| `fs.read("folder")` | `fs.read(path)`, `fs.list(folder)`, `fs.exists(path)` | `Result<Text, Text>`, `Result<List<Text>, Text>`, `Bool` |
| `fs.write("folder")` | `fs.write(path, text)`, `fs.append(path, text)`, `fs.make_folder(path)` | `Result<Unit, Text>` |
| `fs.delete("folder")` | `fs.delete(path)` | `Result<Unit, Text>` |
| `http.get("host/path")` | `http.get("https://host/path/...")` | `Result<Text, Text>` |
| `http.post("host/path")` | `http.post(address, body)` | `Result<Text, Text>` |
| `env.read("NAME")` | `env.read("NAME")`, `env.secret("NAME")` | `Option<Text>`, `Option<Secret>` |
| `clock.now` | `clock.now()`, `clock.today()` | `Int` seconds since 1970, `Date` |
| `random.int` | `random.int(low, high)` | `Int`, both ends included |
| `ai.ask("claude-opus-5-6")` | `ai.ask(model, question)` | `Result<Text, Text>` |
| `tools.call("server/tool")` | `tools.call("server/tool", json)` | `Result<Json, Text>` |
| `progress.keep` | `progress.load(key)`, `progress.store(key, json)` | `Option<Json>`, `Result<Unit, Text>` |

`fs.copy(from, to)` needs `fs.read` and `fs.write`. `fs.move(from, to)` needs `fs.delete` as well.

For login keys, other request types or the status code, use `http.request(method, address, headers, secrets, body)`. It returns `Result<Response, Text>`, and a Response has `status() body() header(name)`. `"GET"` needs `http.get`; `"POST"`, `"PUT"`, `"PATCH"` and `"DELETE"` need `http.post`. A Secret cannot be printed, compared or turned into text, only sent as a header:

```
let key = env.secret("API_KEY").ok_or("set API_KEY")?
let secrets = map.empty().set("Authorization", key.with_prefix("Bearer "))
let response = http.request("GET", "https://api.example.com/me", map.empty(), secrets, "")?
```

`fs.list` returns the names of files and folders directly inside, without their path. Targets cover everything below them. They have no `https://`, no `..` and no wildcards.

## Commands

`sequin check FILE`, `sequin fmt FILE`, `sequin test FILE`, `sequin permissions FILE`, `sequin diff main..branch`, `sequin run FILE --allow 'fs.read("data")' -- arguments`

Repeat `--allow` for each permission. Add `--save FILE` for `progress`, `--tools FILE` for `tools`, and `--ai-tokens N` to change how much `ai.ask` may use.
