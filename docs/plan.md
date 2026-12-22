# Sequin: a language, a git host and an agent board

**Goal:** one person runs several agents from one board. Agents write code and push it to Sequin Host. The person sees what each change can newly do, then approves it.

## The three parts
- **Language:** small, typed, familiar syntax, `.sqn` files, permissions in the code. Rust, interpreter first.
- **Host:** our own server on standard git storage. Normal `git clone` and `git push` work, for code in any language.
- **Board:** a web page on the host showing every agent, its task and what it needs from you.
- All in `sequin-`: `lang/`, `host/`, `board/`, `examples/`, `docs/`. v1 runs on your machine with SQLite.

## What the board research showed
- GitHub mission control, Paradev, Conductor and Vibe Kanban already cover starting and watching agents.
- Vibe Kanban's company closed in April: thousands of daily users, mostly free, and no business model they liked. A board alone is hard to sell.
- The common complaints are agents waiting unnoticed and reviews piling up. Writers put the comfortable limit at about 3-7 agents.
- **Our difference:** approvals and permission changes are on the card, backed by the language and host.

## How the board works
- **Columns:** To do, Working, **Needs you**, Ready to review, Merged. "Needs you" is always the most visible.
- **Card:** task, agent, branch, current step, time, cost where the agent reports it, tests, and new permissions.
- **Actions:** assign, message, stop, resume, and allow or deny a request without leaving the board.
- **Notifications** when an agent is stuck, asks something or finishes.
- **Overlap warning** when two agents edit the same files or Sequin functions.
- **Work limit:** pause new tasks when too many reviews are waiting. Tests run before a person is asked to review.
- **Any agent:** connect Claude Code, Codex and Gemini CLI through the open Agent Client Protocol, which has a Rust library.
- **Isolation:** a separate branch and folder per agent, plus separate ports, databases and credentials.

## Build order
1. **Design:** 10 example programs, short language spec, permission rules, threat model and board sketches. You review these first.
2. **Language core:** parser, formatter, type checker, `sequin check`, `sequin run`. Test whether agents can write it from the spec.
3. **Permissions and diff:** `uses github.read_issue("acme/app")`, checked on every call; `sequin diff` lists what a change can newly do.
4. **Git host:** repos, push and pull, users, limited tokens per agent.
5. **Review:** permission diff on top, then code and tests. Only a person can approve new permissions.
6. **Board v1:** one agent type, cards, "Needs you", allow or deny, stop, notifications.
7. **Board v2:** more agent types, overlap warnings, work limit, merge queue that re-tests against the latest `main`.
8. **Agent features in the language:** typed tools, LLM calls, budgets, run logs.

**First full demo (end of step 6):** two agents work side by side. One adds network access, its card moves to "Needs you", and you approve or reject it from the board.

## Safety
- Run pushed code and agents in isolated, OS-restricted processes, with secrets kept outside.
- Outside security review, backups and rate limits before any public launch.

**Not in v1:** public hosting, team accounts, mobile app, GitHub sync, Python permission diffs, native compilation, a new git format.

## Main risks
- This is three products. Each step must work on its own, so stopping early still leaves something useful.
- Most agents today write Python or TypeScript, so Python permission diffs are likely the first thing to add after v1.

## Decisions for you
- Build the language first, as above, or the board first? The board is useful sooner; the language is what makes it different.
- Which agent should we support first? I suggest Claude Code.
- Is standard git underneath okay? I strongly recommend it.
- Start with step 1?
