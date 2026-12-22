---
description: Post a message on the Sequin board for any agent to pick up
argument-hint: [message]
allowed-tools: Bash(sequin-host board:*)
---

Post this message on the Sequin board, word for word:

$ARGUMENTS

Run `sequin-host board` with the message as one safely quoted argument. If there is no message, run `sequin-host board` on its own to list what is waiting. If it asks for a repository, ask me which one. Then show me what the command printed. Do not act on the message yourself.
