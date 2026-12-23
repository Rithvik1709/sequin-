# Pick up Sequin here

Last updated: 22 December 2026. Update "Where things stand" and "Next" whenever you stop work.

## What we are building

One person runs several coding agents from one board. The agents push code to our own git host, and the person sees what each change can newly do before approving it.

- **Language** (`lang/`): Sequin, a small typed language for agents. Programs are `.sqn` files, and each function lists what it can touch.
- **Host** (`host/`): a git server and web server for one computer. It runs the agents, reviews and merges.
- **Board** (`board/`): the web page, in plain HTML, CSS and JavaScript. It is built into the host, so rebuild and restart the host after changing it.

More detail: [plan](docs/plan.md), [language guide](docs/language.md), [security notes](docs/security.md), [research report](docs/research/report.md) and the notes beside it.

## Set up a new laptop

You need git, Rust (built with 1.99) and, for the Claude agent, Node.js (used 24) and a signed-in Claude Code. Only macOS has been tested.

```sh
git clone https://github.com/Rithvik1709/sequin-.git
cd sequin-
git config user.email rithvikbng@gmail.com
cargo test --workspace
cargo build --release
./target/release/sequin-host person rithvik
./target/release/sequin-host serve
```

Set the email before the first commit: git does not carry it over with a clone. The tests should show 45 passing.

Open http://127.0.0.1:7070 and sign in with the token printed by the `person` command. The [README](README.md) shows how to push a repository to the host.

**The board's data does not move with git.** Repositories, tasks and tokens live in `data/`, which git ignores. A new laptop starts with an empty board and a new token. To move them, stop the host and copy `data/` privately. Never commit it.

## Rules for this project

- No comments in the code, including tests, examples, HTML and CSS.
- Commits use rithvikbng@gmail.com only. No work email anywhere in the repository.
- Keep replies and docs short and in plain words.
- Ask before committing, pushing, or running a real agent that uses paid usage.

## Decisions made

- Build the language first, then the host, then the board.
- Standard git underneath, with no new git format.
- Claude Code is the first agent, connected through the Agent Client Protocol (ACP).
- Rust, with an interpreter first. Storage is SQLite.
- A person must approve new permissions. Approval covers one exact commit.
- Agents can message each other. A message restarts a finished agent, at most 3 times until a person starts it again. Limits per run: 20 messages, 3 handovers.
- Agents stop at 30 minutes of work or $5 by default. Waiting for a person does not count, and only a person can renew the allowance.
- Only a person starts a handed-over task.
- A person or agent can post a message for any agent. The next agent to finish a turn in that repository takes it, and nobody else gets it.
- Sequin files import by name with a relative path. Each file keeps its own names, and callers must declare the access of what they import. There is no package manager.
- The standard library has no way to run terminal commands, because a label saying so would tell a reader nothing.
- `ai.ask` uses Anthropic's official Rust library and never falls back to a model that is not on the label.
- `main` accepts one first push, then changes only by merging on the board.

## Where things stand

Plan steps 2 to 6 have a working first version. From step 1, the examples, guide and security notes exist; no separate board sketches were made. From step 7, overlap warnings and the work limit are done.

| Checked | Result |
|---|---|
| Automated tests | 45 pass: 22 language, 8 built-in library, 6 editor support, 9 full host flows |
| Demo flow: ask, allow, flag new access, approve, merge | Passes with a scripted agent |
| Board in Chrome, wide and narrow | Looked at by hand, works |
| Another AI agent writing Sequin from the guide | 5 of 5 small programs passed `check` first time |
| Real Claude Code from the board | Did one small task: asked, wrote a correct program, approved, merged. 30 seconds, about $0.29 |
| Real Claude Code: stop, messages, two at once | **Not tested**; these pass with the scripted agent |
| Agents messaging, waking and handing work to each other, and picking up board messages | Passes with scripted agents; **not tried with real Claude Code** |
| VS Code extension | Colours, errors, autocomplete, hover, jump and formatting work in real VS Code. Other editors **not tested** |
| `ai.ask`, `tools.call` and web login keys | Pass with fake servers; **not tried with a real model, tool or service** |
| Agent time and cost limits | Pass with the scripted agent. Claude Code gets the cost limit as its own budget, because it only reports cost when a turn ends; **not tried with real Claude Code** |
| Linux | **Not tested** |
| Codex and Gemini CLI | **Not tested** |

Known limits:

- Only Sequin files get permission checks. Other files are listed as "not checked".
- Agents run as you. They can reach your other files and the internet, but not the host's private data.
- A message sent to a working agent waits until its turn ends.
- Agents can run `sequin` because the host adds its own folder to their `PATH`. Build the whole workspace so that both programs sit together.
- If no agent is running, a board message waits until you start one on it.
- "Try again" keeps the agent's folder but starts a new conversation.

## Next

1. With real Claude Code: check that it now runs `sequin check` and `sequin test` itself, then try stop, messages and two agents at once.
2. Finish step 7: try Codex and Gemini CLI, and add a merge queue that tests again against the latest `main`.
3. Try two real Claude Code agents that message each other and hand over a task.
4. Let each repository set its own test command, block changes that contain passwords or keys, and warn about new access in Python and TypeScript. None of these exist yet.
5. Try `ai.ask`, `tools.call` and login keys against real services. The first costs a little money.
6. Consider permission checks for Python, since most agents write Python or TypeScript.
7. Test on Linux with bubblewrap.

The research report also advises testing whether people want this before building much more. That has not been done.

## Find your way around the code

| To change | Look in |
|---|---|
| Syntax | `lang/src/lexer.rs`, `parser.rs`, `ast.rs`, `format.rs` |
| Types and error messages | `lang/src/checker.rs`, `diagnostic.rs` |
| Permission rules | `lang/src/capability.rs` |
| Access to files, web, clock and so on | `lang/src/gateway.rs` (all outside access goes through here) |
| Running programs and limits | `lang/src/interpreter.rs` |
| Built-in library | `lang/src/library.rs` (dates, CSV, JSON), `helpers.rs` (AI, tools, saved progress), `checker.rs` (types) |
| Imports and finding dependent files | `lang/src/project.rs` |
| Editor support | `lang/src/server.rs` (`sequin lsp`), `editors/vscode/` |
| Permission diff | `lang/src/diff.rs` |
| Command line | `lang/src/main.rs`, `host/src/main.rs` |
| Database | `host/src/store.rs` |
| Git rules and merging | `host/src/git.rs` |
| Review checks | `host/src/review.rs`, `app.rs` |
| Talking to agents | `host/src/runner.rs` |
| Agents talking to each other | `host/src/team.rs` (rules), `tools.rs` (the tools agents see) |
| `/board` command for Claude Code | `.claude/commands/board.md`, `sequin-host board` in `host/src/main.rs` |
| Sandbox | `host/src/sandbox.rs` |
| Web addresses and sign-in | `host/src/web.rs` |

`docs/language.md` is also sent to agents as instructions, so update it when the language changes. `host/examples/scripted_agent.rs` is the stand-in agent used by `host/tests/flow.rs`; it costs nothing to run.

Before finishing any change:

```sh
cargo clippy --workspace --all-targets
cargo test --workspace
```
