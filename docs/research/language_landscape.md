# Language landscape: programming languages designed for AI agents

Data gathered 22 December 2026. GitHub stars, creation and push dates were read from the GitHub API that day. Labels: **[V]** = checked in a primary source (repo, API, spec, paper page); **[C]** = the author's or vendor's own claim, not independently tested; **[S]** = secondary source or summary only. Nobody compiled or ran any of these languages for this research. "Verified" means "the primary source says or shows this", not "tested".

## What exists: syntax, types, effects, tooling, execution, status

### Takeaway
The field is crowded but shallow: one catalogue tracks 75 projects, nearly all from 2026 and mostly tiny. The best-known one, Vercel's Zero, dropped its source language entirely in December 2026. BAML and MoonBit have real adoption, but neither is built around enforced permissions.

### Cited Findings

**Field size**
- [V] agentlanguages.dev lists 75 languages as of 21 Dec 2026, grouped as syntactic, verification or orchestration. 13 entries are marked "no commits since…", 2 are archived, and only 1 (Hot) is labelled "production-ready". The page's tags include adjacent and unclassified items — [agentlanguages.dev](https://agentlanguages.dev/)
- Bias warning: the catalogue is maintained by Alasdair Allan, author of Vera, one of the listed languages — [agentlanguages.dev](https://agentlanguages.dev/)

**Comparison table (sources in the bullets below)**

| Project | Syntax and types | Effects / permissions | Execution | Status, Dec 2026 |
|---|---|---|---|---|
| Zero, May–Jun 2026 design (v0.1–0.3.4) | Typed systems language; from v0.3.0 a binary graph is the source and `.0` text is a projection | `World` capability parameter, compiler-checked | Native, direct emitters | **Superseded** |
| Zero now (v0.10–0.15) | None: raw x86-64 / AArch64 / Wasm hex bytes | Verifier plus syscall allowlist | Static verifier, isolated guest or emulator | 5,962 stars, active |
| BAML | TypeScript-like; exhaustive `match`, typed `throws` | No effect system found; sandboxes only "proposed" | VM, callable from other languages | 9,713 stars, active, pre-1.0 nightlies |
| MoonBit | Rust/ML-like general-purpose, static | Wasm-based sandbox [C] | Wasm, JS, native | 1.0 reported Nov 2026 [S] |
| Nudge | Small typed DSL, LLM call as an expression | `uses LLM, Tool, IO` in signatures; fail-closed handlers | Bytecode VM; Python/TS output | 20 stars |
| NanoLang | C-like with prefix and infix; mandatory-by-policy tests | Algebraic effects mapped to deployment policy | C transpile or verified VM | 645 stars, v5.1.0 |
| AILANG | Pure functional, Hindley-Milner, no loops | `! {IO, FS}` in signature plus `--caps` at run | Interpreter, partial VM | 39 stars, v1.3.0 |
| Jacquard | Functional, effect rows, content-addressed | Row is the authority manifest; `--allow` at run | Interpreter, native via C | 123 stars, 0.4 research prototype |
| Aver | Functional, no if/loops/exceptions | `! [Http.get]` in signature; host/path limits in `aver.toml` | VM, Rust, Wasm | 79 stars |
| Mog | "Statically typed Lua" | `requires http, log`; host grants | Embedded, native | 148 stars, dormant since Mar 2026 |
| TACIT | Scala 3 subset (not a new language) | Capture checking tracks capabilities | Compiler plus REPL behind MCP | 160 stars, CAIS 26 best paper |

**Zero (Vercel Labs): major change, most secondary coverage is now out of date**
- [V] v0.1.0 was published 16 May 2026 as "the programming language for agents" — [releases](https://github.com/vercel-labs/zerolang/releases)
- [V] The surface changed repeatedly within weeks: "row syntax" in v0.1.4 (24 May), canonical `.0` text in v0.2.0 (28 May), and a binary `zero.graph` store as compiler input with text rejected at the compiler boundary in v0.3.0 (8 Jun) — [releases](https://github.com/vercel-labs/zerolang/releases)
- [V] v0.3.4 (13 Jun 2026) was the last release of that design. Its README described agents using `zero query` and `zero patch` on a semantic graph, with text as a projection for human review: `pub fn main(world: World) -> Void raises { check world.out.write("hello from zero\n") }` — [v0.3.4 README](https://github.com/vercel-labs/zerolang/blob/v0.3.4/README.md)
- [S] InfoQ (6 Aug 2026) described the shared `--json` flag, stable error codes such as NAM003, typed repair metadata, `zero fix --plan --json`, and the rule that any function touching the outside world must take a `World` capability — [InfoQ](https://infoq.com/news/2026/08/vercel-ships-zero-ai)
- [V] On 13 Dec 2026 a PR titled "Merge next into main" added 18,520 lines and deleted 215,817 — [PR #461](https://github.com/vercel-labs/zerolang/pull/461). v0.10.0 (14 Dec) defines a program "as hex bytes plus an intent file, with no compiler, assembler or linker" — [changelog](https://github.com/vercel-labs/zerolang/blob/main/CHANGELOG.md)
- [V] The README now reads "The toolchain for agent-written machine code… with no source language, compiler, assembler, or linker", with a fail-closed verifier, two independent decoders and HMAC-authenticated receipts — [README](https://github.com/vercel-labs/zerolang)
- [V] v0.14.3 (21 Dec) added an `allowed_syscalls` list per project — [releases](https://github.com/vercel-labs/zerolang/releases)

**BAML (Boundary)**
- [V] Created Oct 2023; 9,713 stars, 490 open issues, pushed 22 Dec 2026. It began as a prompting and structured-output DSL and now calls itself "the programming language for agents" — [repo](https://github.com/BoundaryML/baml); an older fork's README calls it "a simple prompting language" [S, search summary] — [fork](https://github.com/quencs/baml)
- [V/C] README: TypeScript look, no `any`, types kept at runtime, typed and statically analysed errors, green threads, built-in tests, and incremental adoption from TS, Python, Go, C# or Java. "Compiles even faster than Go" is a claim — [README](https://github.com/BoundaryML/baml)
- [V] The site describes no effect system or enforced permissions. Sandboxes are "proposed" (BEP-063), formal verification is "researching", and durable execution is a "prototype" — [BAML explore](https://www.boundaryml.com/explore)
- [C] Named users include SAP, AMD, EY, Akamai and Stitch Fix — [BAML explore](https://www.boundaryml.com/explore)
- [V] Current language builds are pre-1.0 nightlies (0.28.1-nightly, 21 Dec 2026) — [releases](https://github.com/BoundaryML/baml/releases)

**MoonBit**
- [S] MoonBit 1.0 was announced on 24 Nov 2026 at the IDEA conference. Team-reported: about 36,000 packages (from about 2,500 in Jan 2026), about 3 million downloads in the latest month, a Wasm-based language-level sandbox, and `moon prove`. The article says it is early and does not displace Rust — [Pandaily](https://pandaily.com/idea-moonbit-1-0-programming-language-ai-agents)
- [S] Its distinctive research is a sampler that prunes ill-typed tokens during generation (ICSE 2024). It first appeared in January 2023 — [catalogue entry](https://agentlanguages.dev/languages/moonbit/)

**Nudge**
- [V] Created 16 Jul 2026; 20 stars; last push 5 Nov 2026 — [repo](https://github.com/NekomyaDev/nudge)
- [V] Example signature: `fn analyze(q: string, hits: [SearchResult]) -> [Finding] uses LLM`. LLM calls take `schema`, `model`, `budget: 0.03 USD` and `retry` — [README](https://github.com/NekomyaDev/nudge)
- [C] Every run writes a trace that replays at zero token cost; budgets are enforced by compiler and runtime — [README](https://github.com/NekomyaDev/nudge)
- [V, docs] An effect with no enclosing handler halts with E0301 ("fail-closed resolution") — [effects.md](https://github.com/NekomyaDev/nudge/blob/main/docs/effects.md)
- The launch post gives no benchmarks, users or limitations — [DEV post](https://dev.to/nekomyadev/i-got-tired-of-parsing-llm-output-by-hand-so-i-wrote-a-programming-language-for-agents-1a9g)

**NanoLang (Jordan Hubbard)**
- [V] Created Sep 2025; 645 stars; v5.1.0 on 11 Dec 2026 — [repo](https://github.com/jordanhubbard/nanolang)
- [V] Each function has a `shadow` test block. The README admits "Missing-shadow enforcement is not universal", and that NanoISA-only compilation slipped to v5.2.0 — [README](https://github.com/jordanhubbard/nanolang)
- [C] Core semantics proved in Coq with no axioms. This covers a subset, not the whole implementation — [README](https://github.com/jordanhubbard/nanolang)
- [V, docs] It generates a reviewable deployment manifest from declared effects, rejects grants that do not cover them, reports unused grants, and records a replay journal — [NSI_EFFECTS.md](https://github.com/jordanhubbard/nanolang/blob/main/docs/NSI_EFFECTS.md)
- It supports both prefix and infix notation, which cuts against its own "unambiguous syntax" aim — [README](https://github.com/jordanhubbard/nanolang)

**AILANG (Sunholo)**
- [V] Created Sep 2025; 39 stars; v1.1.0 to v1.3.0 all released 19–21 Dec 2026 — [releases](https://github.com/sunholo-data/ailang/releases)
- [V] `export func main() -> () ! {IO}` must be run with `ailang run --caps IO` — [README](https://github.com/sunholo-data/ailang)
- [V] Per-call budgets sit in the signature: `! {IO @limit=5, Net @min=1 @limit=3}` — [capability budgets](https://ailang.sunholo.com/docs/reference/capability-budgets)
- [V] Go code generation was removed after v0.60.5. The VM runs 186 of 205 runnable examples natively and falls back to the evaluator for the rest — [implementation status](https://ailang.sunholo.com/docs/reference/implementation-status)
- [C] Written autonomously by AI agents. It ships fine-tuned local models and cuts its teaching prompt from 27k to 2k tokens for them — [README](https://github.com/sunholo-data/ailang)

**Verification-first entrants**
- [S] Rattle (Anthropic, 17 Dec 2026): a Rust-like language with contracts and proofs reaching the executable. It is a research preview, "not maintained", with known holes and not for production — [catalogue entry](https://agentlanguages.dev/languages/rattle.md). [V] 30,713 stars five days after creation — [repo](https://github.com/anthropics/rattle)
- [S] Truss (Bret Taylor, Nov 2026): contracts plus replayable package proofs; the author calls it "just a prototype" — [catalogue entry](https://agentlanguages.dev/languages/truss.md). [V] 945 stars, last push 4 Dec — [repo](https://github.com/finiteloop/truss)
- [S] Vera: mandatory contracts, effect rows, Z3 checks, and no variable names — [catalogue entry](https://agentlanguages.dev/languages/vera/). [V] 431 stars, active — [repo](https://github.com/aallan/vera)

**Orchestration DSLs and research**
- [S] Pel (CMU, Apr 2025): a Lisp-like language where the grammar itself limits what an agent can express. Paper only, no public implementation — [catalogue entry](https://agentlanguages.dev/languages/pel/), [paper](https://arxiv.org/abs/2505.13453)
- [S] Quasar (Penn, Jun 2025): the model writes a Python subset that is transpiled, specifically to avoid teaching a new language. It reports 42% less execution time and 52% fewer user approvals on one agent. No public code — [catalogue entry](https://agentlanguages.dev/languages/quasar/), [paper](https://arxiv.org/abs/2506.12202)
- [V] DSPy is a Python framework, not a language: 39,617 stars, pushed 21 Dec 2026 — [repo](https://github.com/stanfordnlp/dspy)
- [S] Mojo reached 1.0 on 11 Aug 2026. It targets AI/GPU performance, not agents as authors — [Modular](https://modular.com/blog/modular-26-5-mojo-1-0-is-here)

### Inferences
- Any plan text that cites Zero as a live example of "capabilities in signatures" needs correcting. Cite v0.3.4 as a historical design.
- Star counts track the sponsor, not usage: Rattle passed 30,000 in five days while declaring itself unmaintained.
- Common features across the field are now table stakes: JSON diagnostics with stable codes, one canonical form, a bundled agent skill file, and inline tests.

### Gaps
- I found no stated reason from Vercel for the Zero change. PR #461 has a one-line description.
- MoonBit 1.0 rests on one secondary article; I did not find an official 1.0 post.
- I found no independent production case study for any of the new small languages.

## Design principles practitioners argue for, and the strongest counterarguments

### Takeaway
Advocates agree on explicit effects, local reasoning, greppable names, one canonical form and structured errors, but offer mostly anecdote. The strongest objection is that models already write typed mainstream languages well, so a new language must offer something they cannot. Enforced safety is a better answer to that than syntax.

### Cited Findings

**Armin Ronacher, "A Language For Agents" (9 Feb 2026)** — all from [the essay](https://lucumr.pocoo.org/2026/2/9/a-language-for-agents/)
- For: code readable without a language server, braces over significant whitespace, explicit typed results over exceptions, diff-stable formatting, greppable package-prefixed names, local reasoning, and dependency-aware builds.
- Against: macros, re-exports and barrel files, import aliasing, flaky tests, and several separate failure conditions. TypeScript running despite type errors "can gaslight the agent".
- Effects: he sketches `fn issue(...) -> Token needs { time, rng }`. A missing marker is a lint warning that the formatter fixes and propagates. The purpose is precise mocking and review, **not** security enforcement, and he says auto-propagation "might not be the right solution".
- On training data: presence in the weights matters but is not decisive. Zig is under-represented yet passable; Swift is well represented yet its tooling makes agents struggle.
- Evidence is personal experience, with no benchmarks.

**Akita, "What Would Be the Best Programming Language for LLMs?" (9 Feb 2026)** — all from [the post](https://akitaonrails.com/en/2026/02/09/ai-agents-best-programming-language-for-llms/)
- The principles are mostly Claude's output that the author presents: declare every effect, one meaning per operation, capability-scoped effects at module boundaries, queryable dependency graphs, and text as a view over a semantic graph.
- The author calls it "a massive exercise in 'guesswork'", and does not expect it to happen in the short term.
- Existing languages it ranks closest: Lean 4, F* and Idris 2, then Rust, Haskell and Dafny.

**Other camps**
- Vera's author argues that syntax-focused languages are the least likely to be right because LLM failures are about intent and coherence. He concedes that his own benchmark cannot isolate which design choice helps, and that he does not know whether new languages solve the right problem — [Three camps](https://negroniventurestudios.com/2026/05/20/three-camps-alike-in-dignity/)

**Counterarguments**
- No adoption: GitHub's Andrea Griffiths has seen "AI-first" language attempts but none with meaningful adoption; AI may instead favour existing typed languages. [S] The New Stack returned HTTP 403, so this comes from Slashdot's excerpt — [Slashdot](https://developers.slashdot.org/story/26/03/23/0222218/will-ai-force-source-code-to-evolve), original: [The New Stack](https://thenewstack.io/ai-programming-languages-future/)
- Training data (HN comments, not evidence): "given there is no training dataset, any other language would work better with AI", plus a chicken-and-egg problem for adoption. A reply says large synthetic datasets are now feasible — [HN on Mog](https://news.ycombinator.com/item?id=47312728)
- Unusual syntax backfires: one commenter says models are "measurably worse" with non-standard operator precedence (no citation captured) — [HN on Mog](https://news.ycombinator.com/item?id=47312728). Vera's removal of variable names drew the heaviest criticism, including loss of information and of grep — [HN on Vera](https://news.ycombinator.com/item?id=47955118)
- "Why not Deno, WASM or a jail?" Commenters asked what Mog offers beyond Deno's sandbox and chroot — [HN on Mog](https://news.ycombinator.com/item?id=47312728)
- Permissions miss the main risk: one commenter says the danger is permitted calls that are "semantically wrong", and another notes the lack of data tainting against prompt injection — [HN on Mog](https://news.ycombinator.com/item?id=47312728)
- Opaque code: readers objected that code humans cannot read hides security flaws and cannot support an assurance argument — [Slashdot](https://developers.slashdot.org/story/26/03/23/0222218/will-ai-force-source-code-to-evolve)
- Nothing new: Zero's structured errors "have existed for decades", per a commenter — [InfoQ](https://infoq.com/news/2026/08/vercel-ships-zero-ai)

### Inferences
- Sequin should look boring: familiar braces and names, conventional precedence with optional parentheses, and one canonical format. The unusual budget should go only on permissions.
- Ronacher's auto-propagated effects and Sequin's goal conflict. If a tool silently adds permissions to signatures, the signature stays accurate but the reviewer's gate weakens. Auto-fix is safe for internal helpers; widening the entry point's permissions should need explicit approval and show in the diff.
- "Why not a Python subset?" is the question the plan must answer first.

### Gaps
- The full New Stack article was not read (403).
- HN quotes came through a page-summarising tool. Check exact wording before quoting them publicly.

## Does anyone already combine agent-written code with enforced permissions?

### Takeaway
Yes. The niche is occupied by at least six projects, and Jacquard and Aver state nearly the same pitch as Sequin. None of the small languages has significant adoption. The strongest evidence comes from TACIT, which adds enforcement to an existing language instead of inventing one.

### Cited Findings

**Closest matches**
- **Jacquard** (FriendMachine, created 6 Jul 2026, 123 stars, pushed 18 Dec 2026 [V, API]): for "programs written by models and reviewed by people". Every signature lists effects such as `(text) ->{net} text`; omitting one is a type error; the runtime refuses anything not passed with `--allow`, including dynamically loaded code — [README](https://github.com/FriendMachine/jacquard-lang)
  - Its stated limits: research prototype; grants do not isolate hostile native code; no soundness proof; no package manager; authority finer than a whole effect is "a recorded decision, not an enforced boundary"; no human readability results — [LIMITS.md](https://github.com/FriendMachine/jacquard-lang/blob/main/docs/release/0.4/LIMITS.md). No real network adapter ships — [README](https://github.com/FriendMachine/jacquard-lang)
- **Aver** (created Feb 2026, 79 stars, active): "a statically typed language designed for AI to write and humans to review", with effects in signatures and deterministic replay — [README](https://github.com/jasisz/aver). [S] `! [Http.get]` is narrower than `! [Http]`, and `aver.toml` limits reachable hosts and paths — [catalogue entry](https://agentlanguages.dev/languages/aver/)
- **AILANG**: effects checked statically, then granted with `--caps` or an operator-owned `--policy` file (experimental). Its security page says it "is not an OS sandbox", that `FS` covers every path the user can reach unless narrowed, and that `Process` should be treated as full host access — [security model](https://ailang.sunholo.com/docs/reference/security-model)
  - With an explicit but too-narrow `--caps`, the program starts and fails at the first ungranted effect. `--caps auto` grants everything the entry point declares, and installed package shims default to it; the docs warn users to inspect untrusted code first — [security model](https://ailang.sunholo.com/docs/reference/security-model)
- **Mog**: scripts declare `requires http, model`; the host grants or refuses. Embedded only, no standard I/O. Its README claims scripts cannot escape [C] — [README](https://github.com/voltropy/mog). Dormant since 9 Mar 2026 [V, API] — [repo](https://github.com/voltropy/mog)
- **Boruna** (9 stars, last push 30 Nov 2026): `fn get_time() -> Int !{time}`, enforced in its VM, with policy gates, approvals and hash-chained evidence — [S] [catalogue entry](https://agentlanguages.dev/languages/boruna/), [repo](https://github.com/escapeboy/boruna)
- **NanoLang**: effects compiled to a least-privilege deployment manifest — [NSI_EFFECTS.md](https://github.com/jordanhubbard/nanolang/blob/main/docs/NSI_EFFECTS.md)
- **Kujo** (Jun 2026): runtime only; runs are trusted by default and `--untrusted` restricts them; explicitly "not a sandbox" — [S] [catalogue entry](https://agentlanguages.dev/languages/kujo.md)

**Same goal without a new language**
- **TACIT** (Odersky's group; submitted Mar 2026, revised May 2026): agents write Scala 3 with capture checking, and the compiler rejects code using capabilities its type does not declare — [arXiv](https://arxiv.org/abs/2603.00991). Best Paper at CAIS 26, and a ready-made agent, ATC, with deny-by-default permissions — [repo](https://github.com/lampepfl/tacit)
  - Authors' results: with sensitive data wrapped as `Classified`, 100% of attacks blocked for both models tested. Without it, 98.5% (Claude Sonnet 4.6) and 91.6% (MiniMax M2.5). Task performance was similar to normal tool calling, with one drop of about 1.7 points on SWE-bench Lite — [paper](https://arxiv.org/html/2603.00991v2)
  - Limits: spawned processes leave the guarantee, side channels are uncovered, `@assumeSafe` is an escape hatch, and the authors recommend a sandbox as well — [paper](https://arxiv.org/html/2603.00991v2)
- **Monty** (Pydantic): a Python-subset interpreter where filesystem, environment and network do not exist except through functions the host passes in. 9,381 stars, v1.8 betas in Dec 2026 — [repo](https://github.com/pydantic/monty). It has no permissions in signatures; authority sits in host code (inference from the README)

### Inferences
- "Permissions visible in signatures and enforced" is **not** a unique claim. The plan should name Jacquard, Aver, AILANG and TACIT and explain the difference.
- Openings that look less covered:
  1. **Fine-grained permissions in the signature itself** (this host, this path, read-only). Jacquard lacks enforcement below a whole effect; Aver puts hosts and paths in a config file; AILANG uses flags and policy files. AILANG also has a "Parameterised Effects" page that I did not read, so check it first.
  2. **Fail before start.** Refuse to run when grants do not cover declared permissions, unlike AILANG's explicit-`--caps` path.
  3. **Permission diffs for reviewers**, where widening authority is the headline of the change.
  4. **OS-level confinement by default.** Jacquard, AILANG and Kujo each say their language layer is not a sandbox. "Safe to run" is not honest without a second layer.
  5. **Data-flow limits** (secrets cannot reach the network). TACIT's results suggest this matters more than effect lists alone; AILANG has a partial version.
- Avoid an "auto-grant what the code asks for" mode. It lets untrusted code choose its own permissions.
- Subprocess access defeats the model everywhere it was documented. Leave it out of v1 or treat it as full access.
- A credible first milestone is a comparison against Monty and TACIT on the same tasks, since those are the real alternatives.

### Gaps
- I did not test any enforcement claim or look for bypasses.
- I found no user study showing that reviewers read effect signatures or catch more problems with them. Jacquard says it has none.
- Papers seen in search but not read: ETAS ([2607.17780](https://arxiv.org/pdf/2607.17780)), LACUNA ([2605.28617](https://arxiv.org/pdf/2605.28617)), and "Access Control for Agentic AI: From Permissions to Effects" ([2611.40914](https://arxiv.org/pdf/2611.40914)).

## What has failed or been abandoned, and why?

### Takeaway
Token-saving syntax experiments went quiet fastest, often within weeks, and prompt DSLs lost ground as their core feature moved into model APIs. Authors rarely explain why they stop, so most causes below are inference.

### Cited Findings
- **Zero's source language**: removed after about seven months, replaced by raw machine code — [PR #461](https://github.com/vercel-labs/zerolang/pull/461), [README](https://github.com/vercel-labs/zerolang). No reason found.
- **LMQL**: last release v0.7.3 on 14 Oct 2023, last push May 2025, not formally archived, 4,231 stars — [repo](https://github.com/eth-sri/lmql). Context: providers such as OpenAI built JSON Schema constrained decoding into their APIs — [JSONSchemaBench](https://arxiv.org/html/2501.10868v1)
- **NERD**: English words instead of symbols to save tokens, with no type system — [catalogue entry](https://agentlanguages.dev/languages/nerd/). 175 stars; created 31 Dec 2025, last push 24 Jan 2026 — [repo](https://github.com/Nerd-Lang/nerd-lang-core)
- **Sever**: single-character opcodes; the README frames it as a thought experiment — [agentlanguages.dev](https://agentlanguages.dev/). Last push 5 Jul 2025, six days after creation — [repo](https://github.com/AvitalTamir/sever)
- **B-IR**: with control-character opcodes, the model rewrote them into English keywords — [agentlanguages.dev](https://agentlanguages.dev/)
- **X07**: JSON syntax trees instead of text; archived, last push Jul 2026, 12 stars — [repo](https://github.com/x07lang/x07)
- **Mog**: the closest dormant project to Sequin; 148 stars, last push 9 Mar 2026, about five weeks after creation — [repo](https://github.com/voltropy/mog)
- Others marked inactive include Codong, Magpie, Tacit (unrelated to TACIT), ll-lang, Laze, Lume, Pact and Valea; Codex is archived — [agentlanguages.dev](https://agentlanguages.dev/)
- **Marsha**: English-like specs compiled to Python by an LLM; dormant for three years, resumed Sept 2026 — [agentlanguages.dev](https://agentlanguages.dev/)

### Inferences
- Pattern 1: a language whose only benefit is fewer tokens or easier generation is overtaken by better models or API features. Enforcement does not erode that way, because a better model still needs limits.
- Pattern 2: single-author projects stall after the launch post. Mog had a working compiler, a small spec and enforced capabilities, and still stopped. Good design alone did not bring users.
- Pattern 3: changing the surface every few weeks, as Zero did, discards whatever docs, examples and training data exist. Sequin should freeze a small core early.
- Survivors with adoption (BAML, DSPy, Monty) let people call them from an existing codebase. Sequin should embed in Python and TypeScript hosts from the first release.

### Gaps
- I found no post-mortem from any abandoned project. Causes are inferred from dates and context.
- "Inactive" reflects public commits only; private work may continue.
