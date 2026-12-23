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

## Limits on agents

An agent stops after 30 minutes of work or at a cost of $5, whichever comes first. Its work is kept, the card moves to "Needs you", and "Continue" gives it the same allowance again. Set other limits in "New task", or change the defaults with `sequin-host serve --task-minutes 60 --task-cost 10`.

- Time spent waiting for your answer does not count.
- Agents that wake each other share the allowance. Only a person can renew it.
- The time limit works for every agent. The cost limit needs an agent that reports its cost, which Claude Code does. The cost is that agent's own estimate, not your bill, and it can go slightly over.

## Agents working together

Every running agent gets five tools: `team` shows who is working on what, `send_message` and `read_messages` let agents talk, `pick_up` takes a message posted for any agent, and `hand_over` creates a task for another agent. You see the messages on the cards.

- A message to a busy agent arrives when its turn ends. A message to a finished agent starts it again, up to 3 times before you need to step in.
- Handed-over tasks wait in "To do" until you start them.

### Message any agent yourself

Post a message on the board and the next agent to finish a turn in that repository picks it up. If no agent is running, it waits, and you can start one on it with a button. Three ways to post:

- On the board, press `/` and write in the message bar. You can also pick one agent there.
- In an agent's message box, start with `/board`.
- In a terminal, run `sequin-host board "your message"`. Set `SEQUIN_DATA` to your data folder if you are somewhere else.

For `/board` in Claude Code, copy `.claude/commands/board.md` to `~/.claude/commands/`, put `target/release` on your `PATH`, and set `SEQUIN_DATA` to the full path of `data`.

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

The [language guide](docs/language.md) is the whole language in one page. There are fourteen programs in `examples/`. `stock_report.sqn` shows how to split a program over several files with `import`.

Some built-in features need a little setup:

- **AI models:** sign in with `ant auth login`, or set `ANTHROPIC_API_KEY`. ([About the `ant` program](https://platform.claude.com/docs/en/cli-sdks-libraries/cli/quickstart).) Each run may use 100,000 tokens unless you change `--ai-tokens`. This costs money.
- **Tools:** pass `--tools FILE`, a JSON file with an `mcpServers` list like the one other agents use. Only tool servers that run on your computer work.
- **Remembering between runs:** pass `--save FILE`.

For colours, autocomplete and errors as you type in VS Code, see [editors/vscode](editors/vscode/README.md).

## Other agents

Add any agent that speaks the [Agent Client Protocol](https://agentclientprotocol.com) with "New agent". Gemini CLI, for example, is `gemini` and `--acp` on separate lines.

## Tests

```sh
cargo test --workspace
```
