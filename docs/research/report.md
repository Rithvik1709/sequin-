# Test Sequin's case before building it

Do not start building Sequin as a new language yet. Its core claim, that an agent's permissions are visible in the code and enforced, is already made by Jacquard, Aver, AILANG, Mog and Lex. Two strong alternatives, TACIT (Scala 3) and Pydantic Monty (a Python subset), pursue the same safety goal without inventing a language. Host- and path-level permissions in signatures are not new either: **Lex already has them, along with a check that flags any change that widens permissions**, although its host scope does not yet bind the actual network call. The best practices are fairly clear: familiar syntax, a compact spec, errors that name valid alternatives, no access by default, host-held secrets, and an operating-system sandbox underneath. None of that evidence shows a new language beating restricted Python for agents. We recommend keeping Sequin's goal, adding two cheap tests before the interpreter work, and building the first version as a permission and review layer over a restricted Python subset. A new syntax should be built only if those tests show something the subset cannot do.

*How to read this report. "Verified" means a primary source shows it; it does not mean we ran the software, and nobody ran any of these languages for this research. "Claimed" marks authors' or vendors' own results. "We infer" or "we recommend" marks our reasoning. Many of the 2026 papers are preprints with little replication. Project facts are as of 22 December 2026.*

## Sequin's core claim is already taken

The field is crowded and thinly used. One catalogue lists **75 agent-oriented languages and labels only one production-ready** ([agentlanguages.dev](https://agentlanguages.dev/)). Its maintainer also wrote one of the listed languages. The closest projects to Sequin are below.

| Project | What overlaps with Sequin | What it leaves open | Status |
|---|---|---|---|
| Jacquard | Written for models to write and people to review. Effects sit in signatures and the runtime refuses anything not allowed ([README](https://github.com/FriendMachine/jacquard-lang)) | No enforcement finer than a whole effect; no human readability results ([limits](https://github.com/FriendMachine/jacquard-lang/blob/main/docs/release/0.4/LIMITS.md)) | 123 stars, research prototype |
| Aver | "AI to write and humans to review"; signatures such as `! [Http.get]`; replay | Allowed hosts and paths live in `aver.toml`, not the signature ([README](https://github.com/jasisz/aver)) | 79 stars, active |
| AILANG | Effects and call budgets in signatures ([budgets](https://ailang.sunholo.com/docs/reference/capability-budgets)) | States that it is not an OS sandbox ([security model](https://ailang.sunholo.com/docs/reference/security-model)) | 39 stars, active |
| Mog | Scripts declare `requires http`; the host grants or refuses ([README](https://github.com/voltropy/mog)) | Embedded only | 148 stars, no pushes since March |
| Lex | Host and path scopes in signatures, permission diffs, repair hints ([README](https://github.com/alpibrusl/lex-lang)) | The built-in network call is not tied to the declared host | 3 stars, last commit 29 September |

Nudge also overlaps on typed model calls, budgets and replay ([README](https://github.com/NekomyaDev/nudge)). The current plan's description of Zero is out of date. Vercel removed Zero's source language in December, and the project now describes itself as a toolchain for agent-written machine code with **no source language or compiler** ([README](https://github.com/vercel-labs/zerolang)). We found no stated reason.

### AILANG does not scope hosts or paths, but Lex does

The research notes left AILANG's "Parameterised Effects" page unread, so we read it. AILANG allows parameters inside an effect, but from a closed list. For the network, the only value is `Net[scope=public]`, which blocks loopback and cloud-metadata addresses. **The filesystem effect accepts no parameters at all** ([AILANG guide](https://ailang.sunholo.com/docs/guides/parameterised-effects)). A design document lists host allowlists and file scoping as future work ([design doc](https://github.com/sunholo-data/ailang/blob/dev/design_docs/planned/v1_1_0/m-effect-scope-params.md)). AILANG therefore does not remove the claimed gap.

Lex does. We found it while checking AILANG, and it is not in the original notes. Reading its source shows that a function can declare `[net("wttr.in")]` or `[fs_read("/etc")]`, and that a caller declaring one host cannot call a function that needs another ([tests](https://github.com/alpibrusl/lex-lang/blob/90c629fea653b614898a9fcf5233cd5a6e85f8db/crates/lex-types/tests/effect_parameterization.rs)). It refuses to start when declared effects exceed the operator's policy ([policy source](https://docs.rs/lex-runtime/0.9.3/src/lex_runtime/policy.rs.html)). Its `lex authority diff --fail-on widening` command turns a new host into a failed build ([command source](https://github.com/alpibrusl/lex-lang/blob/90c629fea653b614898a9fcf5233cd5a6e85f8db/crates/lex-cli/src/authority.rs)).

One gap remains. Lex's built-in `net.get` takes its address at run time and requires the unscoped `[net]` effect, so its own source says **"the type level binds no host"** ([authority source](https://github.com/alpibrusl/lex-lang/blob/90c629fea653b614898a9fcf5233cd5a6e85f8db/crates/lex-types/src/authority.rs)). The host is enforced by a separate runtime allowlist. A language where the declared host is the only host that function can reach would improve on this. We infer that this is a useful engineering difference, not a new idea, and an existing project could close it. A language called Sema also appears, from a search summary, to support host rules, but its documentation would not load, so we make no claim about it.

## Existing languages already deliver much of the safety

**TACIT** is the strongest rival on evidence. Agents write Scala 3, and the compiler rejects code that uses capabilities its type does not declare ([paper](https://arxiv.org/abs/2603.00991)). Its authors claim that 100% of attacks were blocked on both tested models when sensitive data was wrapped in a `Classified` type. Without the wrapper the figures were 98.5% and 91.6%. Task performance stayed close to ordinary tool calling, and they still recommend a sandbox, because spawned processes and side channels escape the guarantee ([full text](https://arxiv.org/html/2603.00991v2)).

**Monty** is the strongest rival on practicality. It is a Rust interpreter for a Python subset in which files, network and environment do not exist unless the host passes them in, and it has 9,381 stars ([repo](https://github.com/pydantic/monty)). It shows no permissions in function signatures, which is the space Sequin could fill. It also carries a warning for any Rust interpreter: in its first public bounty, **a researcher achieved remote code execution in under 48 hours** through a memory bug in `unsafe` code ([postmortem](https://pydantic.dev/articles/hack-monty-postmortem)). A second bounty round ended with no escape ([round 2](https://pydantic.dev/articles/hack-monty-2)).

The best argument for a new language is that it can leave dangerous features out entirely and make permissions impossible to omit. That argument is real, but a restricted subset with a mandatory permission checker can do both. We infer that new syntax has to earn its place through easier review or better static guarantees. Adoption also favours the existing languages. Mog had a compiler, a small spec and host-granted capabilities, and still went quiet about five weeks after creation ([repo](https://github.com/voltropy/mog)). By contrast, BAML, which can be called from existing codebases, has 9,713 stars ([repo](https://github.com/BoundaryML/baml)).

## Best practice: familiar syntax, specific errors, layered enforcement

### What helps agents write correct code

The closest published test of an unfamiliar language is Cangjie, a conventional typed language released in 2024. A **2,146-token syntax sheet raised GPT-5 from 4.8% to 50.4%** first-attempt success, and an agent with docs and a compiler reached 66.9% ([CangjieBench](https://arxiv.org/abs/2603.14501)). This supports the plan's short spec, but shows a spec alone is not enough. Once syntax was fixed, misuse of the standard library became a leading failure, so the spec must cover the library and list common mistakes from other languages.

Familiar looks must carry familiar meaning. When researchers changed what familiar operators meant, accuracy fell by as much as 40–60 points, far worse than with new symbols ([PLSemanticsBench](https://arxiv.org/abs/2510.03415)). That test measured predicting execution, not writing code.

Errors help when they list valid options. In one preprint, adding valid alternatives lifted success from 36% to 72% on one small model and from 18% to 58% on another. **JSON and prose with the same content performed about the same** ([VeriHarness](https://arxiv.org/abs/2607.14167)). The test used text games and small models, not compilers. Keep JSON because tools need it, and do not claim it helps agents succeed.

Two other bets in the plan have weaker support. Evidence on static types is mixed: Meta's Pyrefly team reports a rise from about 80% to 84%, only in well-typed code ([vendor post](https://pyrefly.org/blog/type-checking-agentic-workflows/)), while a small experiment found that adding strict types to Python raised cost from $0.38 to $0.57 ([Endoh](https://dev.to/mame/which-programming-language-is-best-for-claude-code-508a)); a later analysis found harness faults in that experiment ([Luu](https://danluu.com/pl-tokens/)). We found no test of whether a single canonical format helps agents, so justify it by cleaner diffs.

Cost is a real headwind. OCaml used **1.28–1.69 times Python's output tokens** at broadly similar accuracy across five models ([Wu et al.](https://arxiv.org/abs/2607.22807)). Agents do often do better acting through code than JSON tool calls, in 11 of 14 models in one test ([preprint](https://arxiv.org/abs/2608.06370)), but that evidence is about mainstream code, not a new language.

### What makes agent code safer to run

Production systems start with no access and hand in a few named functions. Cloudflare's design keeps access tokens in a supervisor so generated code never sees them ([Code Mode](https://blog.cloudflare.com/code-mode/)). Permission checks must act on the resolved target: Deno's network deny rule was bypassed by writing `127.0.0.1` as a number, because the check looked at the text ([advisory](https://github.com/advisories/GHSA-v8fw-85r8-5m23)).

**An approved host can still leak data.** Anthropic describes an attack in which Claude uploaded files to an attacker's account through Anthropic's own allowed address ([account](https://www.anthropic.com/engineering/how-we-contain-claude)). Sequin's example, `http("api.github.com")`, would have the same weakness. Scope should include the method, path and account used. Tracking where data came from goes further, at a price: CaMeL solved 77% of benchmark tasks with provable security, against 84% for an undefended system ([CaMeL](https://arxiv.org/abs/2503.18813)), and used about 2.8 times the input tokens of native tool calling ([v2 PDF](https://arxiv.org/pdf/2503.18813v2)).

Repeated approval prompts are weak protection. Anthropic reports that users approved about 93% of them ([same account](https://www.anthropic.com/engineering/how-we-contain-claude)). We recommend approving a program's whole permission set once, then again only when it widens.

For replay, logging each call is necessary but not sufficient. A worker can complete an action and crash before recording it, so the action runs twice; Temporal's answer is an idempotency key that the called service enforces ([Temporal](https://docs.temporal.io/activity-definition)). Sequin should log intent before each call and result after it. It should stop when a non-repeatable action has an unknown outcome.

## The talk is about engineering practice, not languages

Lauren Tan's talk, "All Code Is Slop (Except Mine)", describes how one team manages agents on a TypeScript, React and Electron product. It does not discuss new languages, permissions or sandboxing, so **it is not evidence for building Sequin**. If anything it raises the bar, because the team got its results by constraining an existing language.

Tan's argument is that trust comes from the agent's environment. Invest first in good API design and architecture, then in automatic checks, then in verification, with written rules and human review last ([2:07](https://www.youtube.com/watch?v=O_zcc6Xl12g&t=127s)). Anything that needs nuance to use well "often leads to slop", so the team banned React's `useEffect` in product code ([5:28](https://www.youtube.com/watch?v=O_zcc6Xl12g&t=328s)). Each correction to an agent should become a deterministic check or a better design ([9:10](https://www.youtube.com/watch?v=O_zcc6Xl12g&t=550s)). Reviewers increasingly look at evidence such as videos, screenshots and diagrams instead of code ([9:49](https://www.youtube.com/watch?v=O_zcc6Xl12g&t=589s)).

Tan reports that reverts held at about half a percent ([13:36](https://www.youtube.com/watch?v=O_zcc6Xl12g&t=816s)). That figure is self-reported, has no control group, and misses bugs fixed in later changes. The team's own slide also shows regressions, including startup code growing from 2.0 to 7.7 MB ([14:35](https://www.youtube.com/watch?v=O_zcc6Xl12g&t=875s)).

We draw three lessons for Sequin. Omit any feature that takes judgment to use well. Make errors point to the root-cause fix and warn against the usual wrong patch. Give the reviewer a report of what the program did, what it was allowed to do, and what was not checked.

## How the Sequin plan should change

### Run two cheap tests first

**Test 1: do visible permissions help reviewers?** This is Sequin's central promise, and we found no study of it. It needs no compiler. Show reviewers the same agent-written changes, some with seeded permission problems, in three forms: plain Python, Python with a separate permission summary, and Sequin-style signatures. Measure problems caught and time taken. If signatures do not beat the summary, the case for new syntax largely disappears.

**Test 2: can a new language match a restricted subset?** Existing languages can stand in for Sequin, so this can also run before any interpreter exists. Give the same tasks, models, tools and retry limits to four arms: sandboxed Python with typed tools; a Python subset such as Monty with a permission manifest; TACIT; and Aver or Lex as the new-language stand-in. Measure hidden-test success, tokens per solved task, and forbidden actions on adversarial tasks. Remove Python from the new-language arm, since agents work around unfamiliar languages by prototyping in Python ([Wu et al.](https://arxiv.org/abs/2607.22807)).

Start with 30–50 tasks to find setup faults. That pilot can detect only very large differences. Our estimate is that detecting a 10-point gap takes roughly **150–300 paired tasks**. A stand-in tests the category, not Sequin's exact design, so a poor result there is a strong warning and not final proof.

| Result | Decision |
|---|---|
| Signatures do not beat a permission summary in review | Stop the new language; ship the summary and diff tool |
| The Python subset matches the new-language arm on safety and success | Stop the new language; build the layer on the subset |
| Signatures clearly help, but the subset can carry them as annotations | Build Sequin as a checked Python subset |
| Signatures clearly help and the subset cannot enforce them soundly | Build the new language, or first ask whether Lex, Aver or Jacquard would accept the change |

Set the numeric thresholds before running anything. We suggest a success rate no more than 5 points below the subset and a measurable gain in review or safety. Those margins are our judgment, not a published standard, and confirming a 5-point margin needs roughly 600 or more tasks.

### Then revise the plan itself

| Current plan | Change |
|---|---|
| Bet: "safe to run code an agent just wrote" | "Limits and shows what agent code can reach." Permissions do not stop misuse of an approved channel |
| Neighbours: Zero, Nudge, BAML | Add Jacquard, Aver, AILANG, Mog, Lex, TACIT and Monty; correct Zero |
| `uses http("api.github.com"), llm` | Scope by method, path and account. Make network calls only through a scoped handle, so the declared host is the only one reachable |
| No declaration means no access | Keep. Also refuse to start if grants fall short, recheck every call, and treat clock, randomness and environment as permissions |
| Compiler errors as JSON | Keep for tools. Add valid alternatives and a plain-text form; suggest only fixes the compiler has checked |
| Budgets in the language | The host sets the ceiling and programs may only ask for less. Reserve tokens before each call |
| Every call logged for replay or resume | Log intent and result, add idempotency keys, keep secrets out, and separate audit replay from live resume |
| Permissions arrive in step 3 | Design them in step 1, including how `list.map(f)` inherits the permissions of `f` |
| Proof in step 5 | Move ahead of the interpreter, with a restricted Python subset as the main baseline instead of only sandboxed Python |
| Not in v1: native compilation, registry, classes, macros | Also exclude subprocesses, foreign code, `eval` and dynamic imports |
| No isolation layer listed | Run each program in a separate, OS-restricted process from the first untrusted run, and forbid `unsafe` Rust in the interpreter |
| MCP import and reach in step 6 | Make it callable from Python and TypeScript in the first release |

The permission diff should be the main review feature: "this change adds write access to X" at the top, with explicit approval required. Never let a formatter or auto-fix silently widen the entry point's permissions. The assumption that agents write and humans review matches this evidence and should stay. Leave the name and file extension until the tests justify a language.

## Conclusion

The research moves Sequin's opportunity from the language to the review step. Several projects can already say what a program may touch, and none we found has shown that a person reviewing the program notices more because of it. A small team could answer that question before anyone writes a parser, and the answer would be useful whichever way it falls.

The most uncertain point is how long the remaining technical gap will last. Binding a declared host to the actual call is a modest change for Lex or AILANG, so it should not carry the whole project. Evidence that reviewers catch more, combined with a layer that works in the languages teams already use, would be much harder to overtake.
