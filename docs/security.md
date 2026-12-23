# Security notes

Sequin limits and shows what agent-written code can reach. It does not make that code safe.

## What is enforced

- **Sequin programs** start with no access. Each outside call is checked against the function's `uses` list and the permissions given to the run. File links and web addresses are resolved before the check, and redirects are not followed.
- **Runs** stop at a step limit, a time limit, a call depth and a text size.
- **Pushed code** is only run for its tests, with no permissions, inside an operating system sandbox without network access. With no sandbox available, the tests are reported as not run and the merge is blocked.
- **New permissions** need a person's approval. Approval covers one exact commit, so a later push needs a new one.
- **Agent tokens** work for one repository and one branch, and end with the run.
- **Agents can only reach teammates in the same repository.** Programs hold login keys as a `Secret`, which cannot be printed, compared or turned into text. It can still be sent to any website the program is allowed to use, and a website may send it back in its reply.

`ai.ask` sends text only to the model named on the label. If that model declines, Sequin reports it and does not try another one. Text that a program reads may contain instructions aimed at the model, so treat answers as untrusted.

`tools.call` limits which tool a program can use, not what the tool does. Tool servers run outside Sequin with your access, so only list ones you trust.

A change to a shared Sequin file also rechecks every program that imports it, so new access or a break there blocks the merge.

Each agent has a time and a cost limit, counted from when a person starts it. Agents that never report a cost are only held by the time limit, and an agent that reports late can go over its cost limit before the host sees it.

Each run may send 20 messages and hand over 3 tasks. Messages can restart a finished agent 3 times, then a person has to. A person starts every handed-over task.
- **`main`** accepts one first push. After that it changes only by merging on the board.
- **The host** listens on this computer only.

## What is not

- **Other languages are not checked.** The board lists those files so that you can read them yourself.
- **An allowed site can still leak data.** A GET request can carry data in its address, and an approved POST can send anything the program can read.
- **Existing permissions can be misused.** The diff shows new access, not new behaviour within old access.
- **Agents run as you.** The sandbox keeps them out of the host's data and each other's folders. It does not keep them from your other files, your logins or the network. Do not give an agent work you would not let it do in your terminal.
- **One agent can mislead another.** Messages are marked as coming from a teammate, not from you, but an agent may still follow a bad one. Permission requests and reviews still apply.
- **Memory has no fixed limit.** Steps and text size bound it only loosely.
- **Files can change during a check.** Another program that swaps a folder for a link at the right moment could get past a path check.
- **Links to the same file** (hard links) inside an allowed folder are treated as inside it.
- **`sequin run` has no operating system sandbox** beyond the interpreter's own checks.

The Linux sandbox uses bubblewrap and has not been tested. Nobody outside the project has reviewed this code, so do not put the host on the internet.
