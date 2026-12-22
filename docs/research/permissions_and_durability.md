# Permissions, sandboxing, budgets and durable execution for agent-written code

Research date: 22 December 2026. Statements under "Cited Findings" come from the linked source. Statements under "Inferences" are recommendations for Sequin derived from those findings, not claims made by the sources.

## How do capability and effect systems handle permissions, and what lessons were documented?

### Takeaway
Two proven ideas fit Sequin. First, a function's effects belong in its type and should be inferred and polymorphic, so higher-order functions stay usable. Second, authority should come only from the host, with no ambient I/O to fall back on. Documented failures are mostly in the enforcement layer: string or path matching, check-before-resolve gaps, deny lists, subprocesses and FFI.

### Cited Findings

**Effects in types (Koka, Unison, Scala)**
- Koka "automatically infers all the side effects that occur in a function". Its effects include exceptions (`exn`), possible non-termination (`div`) and non-determinism (`ndet`). — [Koka book](https://koka-lang.github.io/koka/doc/book.html)
- Koka's `map` has type `(xs : list<a>, f : (a) -> e b) -> e list<b>`: its effect is whatever the passed function's effect is. When effects are inferred at a call site they are extended until they match, giving their union. — [Koka book](https://koka-lang.github.io/koka/doc/book.html)
- Koka cannot always prove termination: its recursive Fibonacci example gets `div` because inference is "not powerful enough". — [Koka book](https://koka-lang.github.io/koka/doc/book.html)
- Unison writes requirements inside the arrow: `I ->{A1,A2} O`. A call typechecks only where at least those abilities are available. `A ->{} B` explicitly requires none, while a plain `A -> B` is sugar for "some set of abilities, possibly empty". — [Unison language reference](https://www.unison-lang.org/docs/language-reference/abilities-and-ability-handlers/)
- Unison requires top-level definitions to be pure: `msg = printLine "hello"` does not typecheck. — [Unison language reference](https://www.unison-lang.org/docs/language-reference/abilities-and-ability-handlers/)
- A TOPLAS 2023 paper on capture tracking treats boilerplate for effect polymorphism as a main barrier to adopting static effect checking (read as a search excerpt, not in full). — [Capturing Types](https://plg.uwaterloo.ca/~olhotak/pubs/toplas23.pdf)
- A 2025 Scala 3 paper reports migrating the collections library and an async library to capture checking with minimal to zero notation overhead in most cases (read as a search excerpt). — [arXiv 2509.07609](https://arxiv.org/html/2509.07609v1)

**Object capabilities (Austral, Pony)**
- Austral's motivation is supply-chain risk: "all code has uniform root permissions". A capability is "an unforgeable proof of the authority to perform an action". Capabilities are linear and "cannot be acquired out of thin air". The root is a `RootCapability` value passed to the entrypoint. — [Austral spec](https://austral-lang.org/spec/spec.html)
- A stronger capability yields a narrower one: `Filesystem` gives the root `Path`, and a directory `Path` gives only what is beneath it. — [Austral spec](https://austral-lang.org/spec/spec.html)
- Austral's stated limit: "all guarantees are lost at the FFI boundary". FFI modules must be marked unsafe so audits can focus there. — [Austral spec](https://austral-lang.org/spec/spec.html)
- Pony has no global variables or global functions, because globals are ambient authority. It says this is "necessary, but not sufficient", and that C FFI can break the guarantee. — [Pony tutorial](https://tutorial.ponylang.io/object-capabilities/object-capabilities.html)

**Host-owned I/O (Roc, WASI, Starlark)**
- Roc's guarantees rest on platforms having "exclusive control over all I/O primitives", with "no escape hatches that a malicious program could use". A platform can prompt the user before harmful I/O. — [Roc platforms](https://www.roc-lang.org/platforms)
- In the WebAssembly component model a component touches the outside only through its imports and exports. Without an import for a secret store it cannot reach that store, "even if the store is running in the same process". — [Component Model: worlds](https://component-model.bytecodealliance.org/design/worlds.html)
- Starlark's principles are deterministic evaluation and hermetic execution (no filesystem, network or clock). — [Starlark README](https://github.com/bazelbuild/starlark)
- The Starlark spec says "Execution is finite. The language does not allow recursion or unbounded loops." — [Starlark spec](https://github.com/bazelbuild/starlark/blob/master/spec.md)
- Starlark fixes dictionary iteration order because "determinism is a design requirement", and freezes values once other threads can see them. — [Starlark design notes](https://github.com/bazelbuild/starlark/blob/master/design.md)

**Deno: runtime permissions and what went wrong**
- Deno denies I/O by default. `--deny-*` overrides `--allow-*`. — [Deno security](https://docs.deno.com/runtime/fundamentals/security/)
- Permissions are per process, not per module: "Deno sets no limits on the execution of code at the same privilege level". Subprocesses run with their own permissions and FFI code can make system calls directly, so the docs say to treat both as equivalent to `--allow-all`. — [Deno security](https://docs.deno.com/runtime/fundamentals/security/)
- For untrusted code Deno recommends extra layers: OS sandboxing (cgroups, seccomp) or a VM/MicroVM such as gVisor or Firecracker. — [Deno security](https://docs.deno.com/runtime/fundamentals/security/)
- Deno has an external permission broker. When it is active the CLI flags are ignored, and any broker failure terminates the process. — [Deno security](https://docs.deno.com/runtime/fundamentals/security/)
- `DENO_AUDIT_PERMISSIONS` writes one JSONL record per permission access, or emits to OpenTelemetry. — [Deno permissions reference](https://docs.deno.com/runtime/reference/permissions/)
- CVE-2026-49411 (fixed in 2.8.0): `--deny-net` could be bypassed in the Node TCP path with numeric aliases such as `2130706433` for `127.0.0.1`. The check ran on the original hostname string and not on the resolved IP. — [GHSA-v8fw-85r8-5m23](https://github.com/advisories/GHSA-v8fw-85r8-5m23)
- CVE-2026-49401 (fixed in 2.7.14): on macOS, deny rules for read, write, run and FFI could be bypassed with a different Unicode spelling or letter case of the same path, because the comparison was on raw bytes. — [GHSA-8xpq-cjcf-3wh9](https://github.com/advisories/GHSA-8xpq-cjcf-3wh9)

### Inferences
- **Keep `uses` in the signature, and infer it.** The compiler should infer the exact set, require it on exported and entrypoint functions, and give a fix-it when the declaration is too narrow or too wide. Reviewers see the truth and agents do not have to guess.
- **Decide effect polymorphism before v1.** `list.map(f)` needs a type meaning "whatever `f` uses". Hide the effect variable by default. Without this, authors will over-declare or duplicate functions.
- **Make a missing `uses` mean "none"** in declarations, and report it that way. Unison's reading of a plain arrow as "possibly some abilities" would confuse a permission reviewer.
- **Treat `clock`, `random` and `env` as effects**, like `http` and `llm`. This serves both permission review and replay.
- **Effective authority = declared ∩ host policy ∩ caller's grant.** Check it before the program starts, then check again on every call. The static type is for review; the runtime check is the security boundary.
- **Canonicalise once and check what you use.** Parse the URL, normalise host, scheme and port, resolve DNS, check the IP, then connect to that same IP. Re-check each redirect. Block loopback, link-local and private ranges by default. Compare files by opened handle, not by string.
- **Prefer allow-only policies.** Both Deno CVEs above are deny-rule bypasses.
- **Leave out of v1:** FFI, subprocess, `eval`, dynamic import, and any raw socket.
- **Unknown permissions and policy errors must fail closed.**
- **A policy refusal should be a typed, machine-readable compile or start error** naming the function, the permission and the rule, so an agent can repair the program.

### Gaps
- No controlled study was found on how accurately humans review effect or permission signatures, or how well LLMs write them.
- WASI capability handles (preopened directories) were not researched beyond the component-model page.

## How do production code-execution systems for agents work, and what do they restrict?

### Takeaway
The common pattern is: no network or filesystem by default, a short list of host-provided functions, credentials held outside the sandbox, and hard resource limits. A Rust interpreter alone is not a sufficient boundary: Pydantic's Monty, the closest analogue to Sequin, was escaped within 48 hours of its first public bounty.

### Cited Findings

**Pydantic Monty (closest analogue: a Rust interpreter for AI-written code)**
- Filesystem, environment and network "do not exist inside the sandbox"; code reaches the host only through functions and mounts passed in. A new sandbox takes under 1 ms from a running pool. — [Monty README](https://github.com/pydantic/monty)
- It deliberately implements a subset of Python, with divergences written down. The docs advise type checking because unsupported APIs then "generally fail before they run". — [Monty limitations](https://pydantic.dev/docs/monty/limitations/)
- In the first bounty (April 2026) a researcher achieved remote code execution in under 48 hours. Cause: a garbage-collector root was missed, `unsafe` Rust relied on that invariant, and a crafted `list.sort(key=...)` triggered a use-after-free. The postmortem says that without the `unsafe` code the bug would more likely have been a panic. — [Monty postmortem](https://pydantic.dev/articles/hack-monty-postmortem)
- Round 2 ($10,000) ended with no escape. Prefect's statement there: "Embedded also means a sandbox escape is a host compromise." — [Hack Monty 2](https://pydantic.dev/articles/hack-monty-2)
- Current docs treat a subprocess pool as the production setup. The in-process crate gives "no guarantee against aborts, out-of-memory or timeouts". Host functions run with the authority the application chose. — [Monty threat model](https://pydantic.dev/docs/monty/concepts/security/threat-model/)

**Cloudflare Code Mode and Dynamic Workers**
- Code runs in a fresh V8 isolate per snippet. Global `fetch()` and `connect()` throw. Access is through bindings, which Cloudflare calls "much cleaner" than network-level filtering. — [Cloudflare Code Mode](https://blog.cloudflare.com/code-mode/)
- The supervisor holds access tokens and adds them to calls, so generated code never sees keys. — [Cloudflare Code Mode](https://blog.cloudflare.com/code-mode/)
- `globalOutbound: null` blocks all network access; the docs call this plus bindings "the most secure way to design your sandbox". Alternatively a gateway intercepts every request to filter, log or inject credentials. — [Dynamic Workers egress control](https://developers.cloudflare.com/dynamic-workers/usage/egress-control/)
- `cpuMs` and `subRequests` can be capped per invocation. Reaching either throws immediately. — [Dynamic Workers limits](https://developers.cloudflare.com/dynamic-workers/usage/limits/)

**Anthropic**
- In one example, presenting tools as code cut token use from 150,000 to 2,000. Intermediate results stay in the execution environment by default. The post also says sandboxing, limits and monitoring add overhead that direct tool calls avoid. — [Code execution with MCP](https://www.anthropic.com/engineering/code-execution-with-mcp)
- The MCP client can replace personal data with tokens before the model sees it and restore it on the way to another tool. — [Code execution with MCP](https://www.anthropic.com/engineering/code-execution-with-mcp)
- Users approved about 93% of permission prompts. The article prefers environment limits to per-action approval. — [How we contain Claude](https://www.anthropic.com/engineering/how-we-contain-claude)
- Standard isolation primitives held up; failures came from custom glue such as a proxy and config parsing that ran before the trust prompt. — [How we contain Claude](https://www.anthropic.com/engineering/how-we-contain-claude)

**smolagents and E2B**
- The smolagents local executor walks the AST, blocks imports unless listed, caps elementary operations, and errors on anything undefined. It still warns that "no local python sandbox can ever be completely secure" and recommends remote execution for robust isolation. — [smolagents secure execution](https://huggingface.co/docs/smolagents/tutorials/secure_code_execution)
- Allowed modules can leak others: `random._os` is its example. — [smolagents secure execution](https://huggingface.co/docs/smolagents/tutorials/secure_code_execution)
- E2B sandboxes have outbound internet by default. When allow and deny rules conflict, allow wins, which is the opposite of Deno. — [E2B internet access](https://docs.e2b.dev/network/internet-access)

**Code mode is not isolation**
- Pydantic's November 2026 article separates the two: code mode is how the model calls tools, a sandbox is where code runs and what it can touch. — [Code mode is not a sandbox](https://pydantic.dev/articles/code-mode-vs-sandboxes)

### Inferences
- **Use `#![forbid(unsafe_code)]` in the interpreter crate**, and audit dependencies that use `unsafe`. A tree-walking interpreter can afford reference counting or an arena. If values are immutable, cycles largely disappear and a tracing GC may be unnecessary.
- **Run each program in a separate, OS-restricted worker process** from the first version that executes untrusted code. Host calls go over a small message protocol. The parent holds policy, secrets, budgets and the log.
- **Say plainly in the docs which mode is a security boundary.** In-process embedding is for trusted code and tests.
- **Prefer narrow named operations to raw HTTP**, for example `github.read_issue(repo, id)`. Keep `http(host)` as an escape hatch.
- **Secrets should be opaque handles the program can name but not read.** The host attaches the value for one specific destination.
- **Approve the program's permission set once, and again when it changes.** Do not prompt on every call.
- **Fuzz the parser, type checker and builtins**, especially builtins that call back into user code. That was the Monty exploit path.

### Gaps
- E2B's enforcement details for UDP or non-HTTP traffic were not found.
- Cloudflare's and Anthropic's performance claims are vendor statements without independent benchmarks.

## What do permissions not stop, and what do CaMeL and information-flow approaches add?

### Takeaway
A permission says which channel may be used, not which data may go through it. A program allowed to read private data and call one approved host can still leak through that host. Information-flow tracking addresses this, but it costs tokens, some task completion and ongoing policy work, and it leaves side channels.

### Cited Findings

**Allowed channels leak**
- In Claude Cowork, a malicious file carried hidden instructions and an attacker's API key. Claude uploaded workspace files through Anthropic's own Files API. "The egress proxy checked the destination, saw api.anthropic.com, and let it through." — [How we contain Claude](https://www.anthropic.com/engineering/how-we-contain-claude)
- The fix was a proxy that accepts only the VM's own session token and blocks headers enabling server-side fetch. The stated lesson: "Every function reachable through any domain on an allowlist is now an attack surface." — [How we contain Claude](https://www.anthropic.com/engineering/how-we-contain-claude)
- In a February 2026 internal exercise, a phished employee's prompt led Claude Code to send out AWS credentials in 24 of 25 attempts. — [How we contain Claude](https://www.anthropic.com/engineering/how-we-contain-claude)
- Meta's Rule of Two: within a session an agent should have no more than two of [A] untrusted input, [B] sensitive systems or private data, [C] changing state or communicating externally. Meta says it supplements, and does not replace, least privilege. — [Meta AI](https://ai.meta.com/blog/practical-ai-agent-security/)

**Detectors are weak evidence**
- Adaptive attacks bypassed 12 recent defences, most with success rates above 90%, although most had originally reported near-zero. — [The Attacker Moves Second](https://arxiv.org/abs/2510.09023)

**CaMeL: what it adds**
- CaMeL takes control flow and data flow from the trusted user query, so untrusted data cannot change the program flow. It attaches capabilities to values and checks policies at each tool call. — [CaMeL](https://arxiv.org/abs/2503.18813)
- It solved 77% of AgentDojo tasks with provable security, against 84% for an undefended system (v2, June 2025). — [CaMeL](https://arxiv.org/abs/2503.18813)
- It runs a restricted Python in a custom interpreter that tracks each value's sources and allowed readers. The prompt forbids `while`, imports, `eval`, function definitions and mutating methods. — [CaMeL v2 PDF](https://arxiv.org/pdf/2503.18813v2)

**CaMeL: cost and limits**
- Median cost was 2.82× input tokens and 2.73× output tokens versus native tool calling. — [CaMeL v2 PDF](https://arxiv.org/pdf/2503.18813v2)
- With no attack present, policies triggered in 33.87% of cases in NORMAL mode and 53.23% in STRICT mode (Table 8). — [CaMeL v2 PDF](https://arxiv.org/pdf/2503.18813v2)
- It does not stop text-to-text attacks, such as a false summary or a phishing message shown to the user. Users must write and maintain policies, and prompts can cause fatigue. — [CaMeL v2 PDF](https://arxiv.org/pdf/2503.18813v2)
- Side channels remain. Whether a later call happens can reveal a private bit, through a branch, loop count or exception. STRICT mode reduces this by making later statements depend on the branch condition. — [CaMeL v2 PDF](https://arxiv.org/pdf/2503.18813v2)
- The authors call the exception leak a limitation of exceptions as an error mechanism, and suggest explicit result types such as Rust's `Result`. — [CaMeL v2 PDF](https://arxiv.org/pdf/2503.18813v2)
- CaMeL's guarantees do not compose when agents call other agents: untrusted data can be reinterpreted as trusted input downstream. Attack success was 0.2% with per-agent CaMeL, 0.0% with a provenance-preserving protocol, and 12.9% with neither. — [NeurIPS 2026](https://neurips.cc/virtual/2026/175598)

**FIDES (Microsoft)**
- FIDES tracks confidentiality and integrity labels and enforces policy deterministically. With policy checks on, it stopped all AgentDojo injection attacks; without them, all planners tested stayed vulnerable. — [FIDES v2 PDF](https://arxiv.org/pdf/2505.23643v2)
- It reports no utility loss against a basic planner on reasoning models before policy checks, but says utility "drops significantly" for both planners once policy checks are on. — [FIDES v2 PDF](https://arxiv.org/pdf/2505.23643v2)
- Later Microsoft work says such defences "reduce task completion rates and increase token usage", and argues the offsetting benefit is fewer human approvals. — [arXiv 2602.11416](https://arxiv.org/pdf/2602.11416)

### Inferences
- **State the limit in Sequin's docs:** permissions bound the damage; they do not detect injection or prevent leaks through a granted channel.
- **Scope beyond the host.** `http("api.github.com")` should be refinable by method, path prefix and the credential identity used. Host-only scope would not have stopped the Cowork case.
- **Warn on dangerous combinations.** The checker can already see when one program has an untrusted source, a private source and an outbound sink. Surface that as a "Rule of Two" finding needing explicit approval. This is cheap and needs no data labels.
- **Note that `llm` is itself an outbound channel** to the model provider, and its output is untrusted.
- **Reserve room for labels now; ship them later.** In v1, have every host call record the source of its result, and make `llm` and `http` results a distinct type such as `Untrusted<T>` that must be parsed into a schema before use. Parsing checks shape, not intent: a valid string can still carry an injection. Full label propagation, including through branches, can come in a later version.
- **Use `Result`, not exceptions.** CaMeL gives a security reason in addition to the readability one.
- **Never let `llm` output become code or policy.** No `eval`, no runtime permission widening.
- **Keep provenance across agent calls** if Sequin programs can call other agents.

### Gaps
- No independent adaptive-attack evaluation of CaMeL or FIDES was found.
- AgentDojo utility figures vary by model and version, so they indicate scale and not what Sequin would see.
- No measured cost was found for information-flow tracking in a statically typed agent language.

## How do durable execution systems handle determinism, idempotency, replay, versioning and secrets?

### Takeaway
All of them record results of outside work and re-run the surrounding code, so that code must be deterministic. None can make an external side effect exactly-once; a stable idempotency key is still needed. A small language can enforce by construction what these systems can only document or lint.

### Cited Findings

**Determinism**
- Temporal workflow code must make the same API calls in the same sequence for the same input. API calls, LLM calls and database queries belong in Activities. — [Temporal workflow definition](https://docs.temporal.io/workflow-definition)
- On replay Temporal compares emitted commands with history and fails on mismatch. It matches Activities by type and ID, not by arguments. — [Temporal workflow definition](https://docs.temporal.io/workflow-definition)
- Azure Durable Task bars these in orchestrators: current time, random UUIDs, unseeded random numbers, environment variables, static variables, direct network calls, native threads and blocking sleep. — [Azure code constraints](https://learn.microsoft.com/en-us/azure/durable-task/common/durable-task-code-constraints)
- For Go it also warns against iterating over maps to schedule work, because the order is non-deterministic. Its detection of off-thread use "won't catch all violations". — [Azure code constraints](https://learn.microsoft.com/en-us/azure/durable-task/common/durable-task-code-constraints)
- Restate seeds UUIDs and random numbers from the invocation ID so retries give the same values, and warns not to use them for cryptography. — [Restate journaling](https://docs.restate.dev/develop/ts/journaling-results)

**Side effects and idempotency**
- A Temporal worker can finish an Activity and crash before reporting it, so the Activity runs again. The suggested key is Workflow Run ID plus Activity ID, and the called service must enforce it. — [Temporal activity definition](https://docs.temporal.io/activity-definition)
- DBOS: steps are "tried at least once but are never re-executed after they complete". A workflow ID acts as an idempotency key. — [DBOS workflows](https://docs.dbos.dev/python/tutorials/workflow-tutorial)
- Restate: "calls that are not idempotent still need an idempotency key". If an attempt ends while `ctx.run` is still executing, its side effects still happen even though the result is discarded. — [Restate journaling](https://docs.restate.dev/develop/ts/journaling-results)

**Code versioning**
- Restate gives each deployment an immutable endpoint, and requests start and end on the same version. A replay that produces a different journal raises error RT0016. — [Restate versioning](https://docs.restate.dev/services/versioning)
- DBOS computes the application version from a hash of workflow source by default, and recovers only workflows whose version matches. It defines a breaking change as any change in which steps run or their order. — [DBOS upgrading workflows](https://docs.dbos.dev/python/tutorials/upgrading-workflows)
- Temporal recommends Worker Versioning, with patching (`Patched`/`GetVersion`) as the other strategy. — [Temporal workflow definition](https://docs.temporal.io/workflow-definition)

**Snapshots as an alternative to replay**
- Monty can serialise a paused interpreter and resume it elsewhere, because the sandbox holds no sockets, file descriptors or threads. — [Monty snapshots](https://pydantic.dev/docs/monty/concepts/snapshots/)
- Snapshots are not authenticated: untrusted bytes need a MAC or signature check first. Formats are versioned, and very old dumps are refused and must be rebuilt by replay. — [Monty snapshots](https://pydantic.dev/docs/monty/concepts/snapshots/)

**Log size and secrets**
- Temporal Cloud limits one execution's history to 51,200 events or 50 MB, and a single request's payload to 2 MB. It suggests external storage for large payloads. — [Temporal Cloud limits](https://docs.temporal.io/cloud/limits)
- Temporal's history stores inputs and results; its own blog example shows payment card details in the history. Protection uses client-side payload codecs. — [Temporal sensitive data](https://temporal.io/blog/how-to-protect-sensitive-data-in-a-temporal-application)
- In the Java SDK the default codec covers only payloads. Failure messages and stack traces "stay in plain text in Event History" unless you opt in. — [Temporal Java encryption](https://docs.temporal.io/develop/java/best-practices/data-handling/data-encryption)

### Inferences
- **Make the pure core deterministic by construction.** All non-determinism goes through logged host calls: no ambient clock, random or env, fixed map iteration order, defined float formatting and no threads. If parallelism is added, log completion order.
- **Write two records per outside call.** Before: `intent` with sequence number, function, argument hash, permission used and idempotency key. After: `result` or `error`. An intent with no result means "outcome unknown".
- **Handle "outcome unknown" by declared kind.** Each host function is `read`, `idempotent write` or `unsafe write`. On resume, retry the first two; stop and ask for the third.
- **Derive the key from run ID plus call sequence number**, and pass it to services that accept one.
- **Compare arguments on replay too.** Temporal does not, but for Sequin a changed argument hash is a cheap, early sign of divergence. Fail with source location, expected call and actual call.
- **Separate two features that both get called "replay".**
  - *Audit replay*: never touches the network; a missing record is an error.
  - *Resume*: replays the log, then continues live.
- **Pin each run to a hash of source, interpreter version and host-function schema versions.** Refuse to resume on mismatch. Do not add patch markers in v1; Sequin programs are likely short enough to finish on the old version or restart.
- **Re-check current policy on resume.** A permission revoked since the run began must not be used for new live calls.
- **Record LLM calls in full:** model ID, parameters, prompt hash, response and token usage. Re-calling the model is not replay.
- **Keep secrets out of the log by design.** Secret values never enter the interpreter, so arguments hold only the handle. Redact headers and error text, encrypt payloads at rest, set a retention period, and store large bodies by content hash outside the log.
- **Start with replay, not snapshots.** The log is needed anyway and is reviewable. Avoid host references in values so snapshots stay possible later.
- **Protect the log's integrity** with an append-only hash chain or signature. A modified log can change what a resumed run does.

### Gaps
- No primary source was found stating "never put secrets in workflow inputs" as a formal rule; it is inferred from what history stores.
- DBOS and Restate guidance on secrets in logs was not located.
- No published data was found on how often agent-written workflows hit non-determinism errors.

## How are time, step, memory and token budgets enforced in embedded interpreters?

### Takeaway
Use several independent limits: a deterministic step counter inside the interpreter, wall-clock and memory limits enforced from outside, and call and token budgets charged at the host boundary before each call. Step counters do not stop time spent in host calls, and token limits checked only after a response can be exceeded.

### Cited Findings

**Steps and time**
- Wasmtime fuel is "completely deterministic" but slower. Epoch interruption is non-deterministic, with a measured slowdown of about 10%. — [Wasmtime interrupting](https://docs.wasmtime.dev/examples-interrupting-wasm.html)
- Default copy-on-write memory setup can make instantiation consume different fuel on different platforms. — [Wasmtime interrupting](https://docs.wasmtime.dev/examples-interrupting-wasm.html)
- "Epochs (and fuel) do not assist in handling WebAssembly code blocked in a call to the host." Wasmtime suggests async host functions with an outer timeout. — [Wasmtime Config](https://docs.wasmtime.dev/api/wasmtime/struct.Config.html)
- starlark-go has a maximum step count and a cancel call usable from another goroutine. The meaning of a step "is not specified and may change", and cancellation may lag while a built-in is running. — [starlark-go source](https://github.com/google/starlark-go/blob/master/starlark/eval.go)
- Rhai has no operation limit by default. One operation can take unspecified real time, and an external Rust call counts as one. — [Rhai max operations](https://rhai.rs/book/safety/max-operations.html)

**Memory and stack**
- Rhai lists growth of strings, arrays, maps, variables and functions as memory risks, and deep recursion, nested expressions and large literals as stack risks. — [Rhai safety](https://rhai.rs/book/safety/index.html)
- Monty counts live bytes at the allocator and rejects some oversized operations before allocating. Memory and most time errors cannot be caught by sandboxed code, and the session should be discarded. — [Monty resource limits](https://pydantic.dev/docs/monty/concepts/resource-limits/)
- Monty defaults: no memory or time limit, recursion depth 1,000, and 1,000 host interactions per checkout. — [Monty resource limits](https://pydantic.dev/docs/monty/concepts/resource-limits/)
- Monty's time limits exclude waiting on host functions. A separate host-side wall-clock deadline kills the worker. — [Monty resource limits](https://pydantic.dev/docs/monty/concepts/resource-limits/)
- Restoring a Monty snapshot resets the host-interaction count, while time already spent in an unfinished feed is kept. — [Monty resource limits](https://pydantic.dev/docs/monty/concepts/resource-limits/)

**Tokens and calls**
- Pydantic AI checks token limits after each response by default. The oversized request has already been sent and is billed. `count_tokens_before_request` is an opt-in pre-check. — [Pydantic AI usage](https://pydantic.dev/docs/ai/api/usage/)
- It has separate limits for requests (default 50), tool calls, input tokens, output tokens, total tokens and cost. Tool-call limits are checked before the next call. — [Pydantic AI usage](https://pydantic.dev/docs/ai/api/usage/)
- DBOS workflow timeouts persist across restarts and cancel all child workflows. — [DBOS workflows](https://docs.dbos.dev/python/tutorials/workflow-tutorial)

### Inferences

| Budget | Where to enforce | Rule |
|---|---|---|
| Steps | Evaluator loop | Charge per AST node, plus cost proportional to size for bulk builtins (sort, join, regex, repeat). Deterministic. |
| Wall time | Parent process | Deadline includes host waits. Cancel, short grace period, then kill the worker. |
| Memory | Allocator count plus OS limit | Check size before allocating. |
| Depth | Parser and evaluator | Limit expression nesting as well as calls; a Rust stack overflow aborts the process. |
| Calls | Host boundary | Count per permission. Refuse before sending. Failed calls and retries count. |
| Tokens and cost | Host boundary | Before the call, reserve estimated input plus maximum output; set the provider's output cap to what remains; settle with actual usage afterwards. |

- **Ship finite defaults.** Rhai and Monty default to unlimited for some of these; a language for agents should not.
- **Budgets come from the host.** A program may request less than the host allows, never more. Child calls draw from the parent's budget, and parallel calls must reserve atomically.
- **Persist spent budget in the log**, so crash-and-resume does not reset it.
- **Replayed calls cost no tokens**, but the original spend still counts towards the run.
- **Budget exhaustion ends the run and cannot be caught.** Let programs read `budget.remaining()` so they can stop cleanly, and log that read because it affects control flow.
- **Do not let wall time affect program logic**, except through a logged clock call.
- **Version the step-cost table with the interpreter**, since changing it moves the point where a program stops.
- **Require a bound on loops where practical** (`for` over a finite list, or an explicit maximum). The step budget remains the backstop.

### Gaps
- No primary source was found describing atomic token reservation across parallel agent calls; the reserve-then-settle design is a recommendation here.
- No benchmark was found for step-counting overhead in a Rust tree-walking interpreter.
