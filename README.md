# Sequin

Run several coding agents from one board, and see what each change can newly do before you merge it.

- **Language** (`lang/`): a small typed language for agents. Every function lists the files, sites and settings it can touch, and the interpreter blocks everything else.
- **Host** (`host/`): a git server for this computer. Normal `git clone` and `git push` work, for code in any language.
- **Board** (`board/`): every agent, its task and what it needs from you.

Early version, tested on macOS only. Read [the security notes](docs/security.md) before relying on it.

## Start

You need Rust and git. The built-in `claude` agent also needs Node.js and a signed-in Claude Code.

```sh
cargo build --release
./target/release/sequin-host person your-name
./target/release/sequin-host serve
```

Open http://127.0.0.1:7070, sign in with the token from the second command, and create a repository. Then push a `main` branch to it, using the same token as the password:

```sh
git remote add sequin http://your-name@127.0.0.1:7070/git/my-repo.git
git push sequin main
```

Create a task on the board to start an agent. It works in its own copy, on its own branch.

## Write Sequin

```
fn main() -> Result<Unit, Text> uses fs.read("notes") {
    print(fs.read("notes/today.txt")?)
    Ok(())
}
```

```sh
sequin check notes.sqn
sequin run notes.sqn --allow 'fs.read("notes")'
sequin diff main..my-branch
```

The [language guide](docs/language.md) is the whole language in one page. There are ten programs in `examples/`.

## Other agents

Add any agent that speaks the [Agent Client Protocol](https://agentclientprotocol.com) with "New agent". Gemini CLI, for example, is `gemini` and `--acp` on separate lines.

## Tests

```sh
cargo test --workspace
```
