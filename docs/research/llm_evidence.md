# Empirical evidence: LLMs writing unfamiliar languages, and which features help

Evidence labels: **[paper]** = arXiv or conference paper, full text or relevant sections read; **[abstract]** = only the abstract or a search summary was read; **[blog-exp]** = published experiment with data, not peer reviewed; **[vendor]** = vendor's own numbers; **[opinion]** = anecdote. Many 2026 arXiv items are preprints. Items under "Inferences" are this researcher's reasoning, not sourced findings.

## 0. Scorecard: is each Sequin bet supported?

### Takeaway
The best-supported bets are the short spec in the prompt and rich compiler diagnostics (because of their content). JSON as the error format is contradicted as a success driver. Static types have mixed evidence. The one-canonical-format bet is untested. Nothing found shows a new language beating Python for agents; the closest evidence says unfamiliar languages reach similar success at higher token cost, or do worse.

### Cited Findings
| Sequin bet | Verdict | Strongest evidence |
|---|---|---|
| Full spec short enough for a prompt | **Supported, but not sufficient alone** | A 2,146-token syntax sheet took GPT-5 from 4.8% to 50.4% Pass@1 on Cangjie, beating retrieval — [CangjieBench](https://arxiv.org/abs/2603.14501) |
| Familiar syntax | **Supported indirectly, with a trap** | Over four-fifths of no-help failures were foreign syntax — [CangjieBench](https://arxiv.org/abs/2603.14501). Familiar symbols with *changed* meaning hurt far more than new symbols — [PLSemanticsBench](https://arxiv.org/abs/2510.03415) |
| Static types | **Mixed** | Repair improves with types plus detailed errors on a small model — [Shplait study](https://arxiv.org/abs/2606.01522); about 80% to 84% only in well-typed code — [Pyrefly](https://pyrefly.org/blog/type-checking-agentic-workflows/); higher cost on a small task — [Endoh](https://dev.to/mame/which-programming-language-is-best-for-claude-code-508a) |
| Errors carry location and suggested fix | **Content supported** | Valid alternatives gave +36 to +40 points over location plus observed value alone — [VeriHarness](https://arxiv.org/abs/2607.14167) |
| Errors are JSON | **No benefit to success found** | JSON vs same content in prose: +2 points (CI −8 to 12) and 0 points (CI −12 to 12) — [VeriHarness](https://arxiv.org/abs/2607.14167) |
| One canonical format | **Untested** | Adjacent only: removing formatting barely changes accuracy — [Hidden Cost of Readability](https://arxiv.org/abs/2508.13666) |
| Agents act by writing code | **Supported for capable models** | Code matched or beat JSON tool calls in 11 of 14 models — [Bitter Lesson of Tool Calling](https://arxiv.org/abs/2608.06370). This evidence is for *Python*, not a new language |
| Sequin beats sandboxed Python | **Untested; prior leans against on cost** | OCaml cost 1.28–1.69x Python's output tokens at similar accuracy — [Wu et al.](https://arxiv.org/abs/2607.22807) |

### Inferences
- The defensible claim for Sequin is probably safety, reviewability and predictable permissions at acceptable success and cost, not "agents write it better than Python".

### Gaps
- No controlled study was found of a purpose-built agent language against Python on success and tokens. ilo, a token-minimal agent language, claims "0.33x the tokens" from one example in its [README](https://docs.rs/crate/ilo/26.5.0/source/README.md); its published [results.json](https://docs.rs/crate/ilo/26.5.0/source/bench/results.json) contains runtime benchmarks, not agent success rates.

## 1. How do LLMs perform on low-resource or novel languages, and what helps?

### Takeaway
Without help, models mostly fail at the compile step. A compact syntax reference gives the largest cheap gain; a compile-and-retry loop with a strong model gives the highest ceiling at 10–120x the tokens. Results depend heavily on model strength and on how alien the language is.

### Cited Findings
**Closest analogue: Cangjie (general-purpose, statically typed, released 2024; 248 tasks) [paper]** — all from [CangjieBench, ESEM 2026](https://arxiv.org/abs/2603.14501)
- Models: DeepSeek-V3, ERNIE-4.5, Kimi-K2, Qwen3-235B, Qwen3-Coder-480B, GPT-5. Models under 200B parameters were near zero in pilots and were dropped.
- Text-to-code Pass@1, weighted average:

| Method | GPT-5 | Kimi-K2 | Qwen3-Coder |
|---|---|---|---|
| No help | 4.8% | 15.3% | 2.8% |
| 2,146-token syntax reference (20 categories) | 50.4% | 40.7% | 33.9% |
| Retrieval over code | 33.9% | 23.0% | 16.5% |
| Retrieval over docs | 26.2% | 23.8% | 14.1% |
| Agent with docs and compiler | 66.9% (Codex CLI) | 31.9% (iFlow) | 21.4% / 19.0% (iFlow / Qwen Code) |

- The syntax reference gained 22–46 points on every model. Gains were much weaker on class-level tasks: GPT-5 scored 64.0% on function tasks but 23.8% on class tasks with the reference.
- Foreign syntax caused about 83% of failures without help, about 28–30% with the reference, and 56–61% with retrieval. Examples: `if x > 0:` without parentheses, `for i in range(n)`, `|acc, x|` closures.
- Once syntax was fixed, failures moved to API/library misuse (34–42%) and type/mutability (about 16%).
- Showing a Python solution can hurt: GPT-5 with the reference fell from 64.0% to 44.5% on function tasks when also given the Python version.
- Agent runs cost 10–120x a single prompt. Weaker agents did not beat the syntax reference alone.

**Esoteric languages: a worst case**
- Single-prompt and scaffolded setups with full documentation: 0–11% on five esoteric languages versus 100% for the same 80 problems in Python/JavaScript on top models. Three-shot examples added 0.8 points (p = 0.505). Best cell 11.2% (GPT-5.4 xhigh, Befunge-98, interpreter feedback). [paper] — [EsoLang-Bench](https://arxiv.org/abs/2603.09678)
- With a real agent harness, the picture reverses for the strongest models: four-language mean of 99.7% for GPT-5.4 xhigh, 86.9% for Opus 4.6, 66.3% for Sonnet 4.6, 32.5% for GPT-5.4 mini, 24.7% for Haiku 4.5, 11.3% for Kimi K2.5. The same agents differ far less on SWE-bench Verified (6.6-point spread). [paper] — [Metaprogramming study](https://arxiv.org/abs/2606.10933)
- They often succeeded by writing Python that *generated* the target code. Banning this cut Brainfuck from 64 to 27 of 80 (Opus 4.6) and 79 to 29 of 80 (GPT-5.4 xhigh). — [same](https://arxiv.org/abs/2606.10933)
- Written strategy advice barely helped weaker agents; a working helper library did (Sonnet 4.6 on Brainfuck: 12 base, 12 with text, 53 with library). Haiku 4.5 stayed low. — [same](https://arxiv.org/abs/2606.10933)

**Less familiar but real languages: gap is mostly cost for strong models**
- Accuracy changed little across Python, Java, Rust and OCaml (exception: Gemma 4 on OCaml), but OCaml cost 1.28–1.69x Python's output tokens after controlling for problem difficulty (p < 0.001 for all five models). 100 LiveCodeBench problems, 2,000 trajectories; Qwen 3.6, Gemma 4, GLM-5.2, GPT-5.5, Sonnet 4.6. [paper] — [Wu et al.](https://arxiv.org/abs/2607.22807)
- For the two proprietary models the OCaml penalty was 1.30x (GPT-5.5) and 1.28x (Sonnet 4.6); Java and Rust also cost them 1.16–1.36x. — [same](https://arxiv.org/abs/2607.22807)
- For Gemma on OCaml, 92% of failed snapshots were compile-time errors; it often resubmitted byte-identical broken code. Agents also sidestepped by prototyping in Python. — [same](https://arxiv.org/abs/2607.22807)
- Epoch AI's MirrorCode found "little sign of inter-language differences in solve rates" across Python, C, Rust, Go, OCaml and Ada on long tasks with Opus 4.7 and GPT-5.5. Token use differed by a small but significant amount; Ada used about 1.26–1.34x the within-target average. [paper] — [MirrorCode](https://arxiv.org/abs/2606.30182)

**Fine-tuning**
- FORM (physics DSL): general models scored 0% without documentation on two of the task sets. A fine-tuned Qwen3-8B (4,633 compiler-verified examples) reached 97.7% on 664 deterministic tasks versus 75.5% for the best general model *with* docs. On open-ended tasks its strict correctness was only 18.0%, versus 5.6% for the best general model. [paper] — [FORM](https://arxiv.org/abs/2609.23367)
- For R and Racket, fine-tuning was usually best for small models; in-context learning always helped and grew more effective with size; very large models could get worse when fine-tuned on scarce data. [abstract] — [No Silver Bullet, 2025](https://arxiv.org/abs/2501.19085)

**Constrained decoding and intermediate languages**
- Type-constrained decoding for TypeScript cut compile errors by more than half (74.8% on HumanEval, 56.0% on MBPP) versus 9.0% and 4.8% for ideal syntax-only constraints. Functional correctness rose only 3.5–5.5% relative; repair of non-compiling code rose 37% relative. Open models of 2B–34B. [paper] — [PLDI 2025](https://arxiv.org/abs/2504.09246)
- An ACL 2025 industry paper reports grammar constraints help syntax and semantics in logical parsing, but larger models sometimes do better unconstrained. [abstract] — [ACL Industry 2025](https://aclanthology.org/2025.acl-industry.34)
- SPEAC let models write a familiar Python subset and compiled it to UCLID5: 84.8% parsed, versus 12.1% for GPT-4-turbo in-context and 9.1% for fine-tuned GPT-3.5-turbo. Older models. [paper] — [SPEAC, NeurIPS 2024](https://arxiv.org/abs/2406.03636)

### Inferences
- Sequin's case resembles Cangjie (conventional, typed, general-purpose) far more than Brainfuck.
- The spec should list *what not to write* (Python/Rust/TypeScript habits that fail) and give the standard library equal weight, since API errors dominate once syntax is fixed.
- The compiler should recognise common foreign syntax and name the Sequin equivalent. This targets the largest observed failure class.
- A small starter library or runnable examples may help mid-tier models more than extra prose.
- Constrained decoding needs control over the decoder, so it is realistic mainly for self-hosted models.
- SPEAC is a serious rival design: a restricted Python or TypeScript subset that compiles to a safe runtime. It should be a baseline.

### Gaps
- No spec-length ablation was found (for example 1k vs 2k vs 8k tokens), so "short enough" has no measured threshold.
- Cangjie's syntax sheet covered syntax, not the full language. A full-spec prompt is untested there.
- Cangjie predates these models' training cutoffs, so slight exposure is possible.

## 2. Do static types and compiler feedback help? Which error formats? Is JSON better?

### Takeaway
Feedback helps when it says something specific and actionable. Detail and valid alternatives matter; JSON syntax itself showed no success advantage. Types help in some settings, but strong models gain less and types can add cost.

### Cited Findings
**Types and error detail**
- Shplait study (ML-style typed language, almost no code in the wild; 60 single-error programs, 2,400 trials, qwen2.5-coder:14b). Repair success, shown as programs with no error location in minimal mode / with location. [paper] — [Krishnamurthi & Flatt](https://arxiv.org/abs/2606.01522)

| Feedback | qwen2.5-coder:14b | claude-haiku-4.5 | haiku-4.5, names obfuscated |
|---|---|---|---|
| Tests only, no types | 24.6 / 41.2% | 90.4 / 95.0% | 59.3 / 65.9% |
| Minimal type error | 34.6 / 47.8% | 90.0 / 96.2% | 43.6 / 63.1% |
| One error location | 32.9 / 60.9% | 87.9 / 99.7% | 60.4 / 70.6% |
| Full inference context | 40.7 / 63.4% | 92.5 / 98.4% | 64.3 / 74.4% |

- The trend was significant for the small model (p = 0.0036 and 4.0×10⁻⁷). For Haiku most of the gap vanished at the ceiling, and with obfuscated names a *terse* type error did worse than tests alone. — [same](https://arxiv.org/abs/2606.01522)
- When a fix passed the type checker it also passed all tests 97.9% of the time (854 of 872), but the authors warn this may reflect their simple single-error design. Success nearly always came on the first edit (median 1 turn). — [same](https://arxiv.org/abs/2606.01522)
- Meta's Pyrefly team: type checking raised success from about 80% to 84% and cut steps *only in well-typed code*. With low type coverage there was no meaningful gain, and errors distracted the agent. Checking on every edit, as a separate message, worked best; one check at the end was too late. Models: Sonnet 4.5, GPT-5.3, an Opus model. [vendor / blog-exp; no confidence intervals in the transcript] — [Pyrefly](https://pyrefly.org/blog/type-checking-agentic-workflows/)
- 94% of compile errors in LLM-written TypeScript were type errors; 6% were syntax. Models 2B–34B. [paper] — [PLDI 2025](https://arxiv.org/abs/2504.09246)
- Agents bypass types: AI-authored TypeScript pull requests were 9x more prone to use `any` than human ones. [abstract] — [MSR 2026](https://arxiv.org/abs/2602.17955)

**Evidence against types as an efficiency win**
- Small Git clone in Claude Code (Opus 4.6, 20 runs per language): Python $0.38, Python with strict mypy $0.57, TypeScript $0.62, Ruby $0.36, Ruby with Steep $0.84. Almost all runs passed. The author is a Ruby committer and notes the task is small. [blog-exp] — [Endoh](https://dev.to/mame/which-programming-language-is-best-for-claude-code-508a)
- Dan Luu found harness faults in that benchmark, including runs scored against another run's executable. In Luu's own larger tests (zstd decoder, Pandoc clone; GPT-5.6 Sol), neither static nor dynamic dominated; popular languages tended to do better and obscure ones worse. [blog-exp; two tasks] — [Luu](https://danluu.com/pl-tokens/)

**JSON versus prose, and suggested fixes**
- VeriHarness, 50 paired text-game tasks per model, four-call cap. [paper, two independent authors] — [Ray & Goyal](https://arxiv.org/abs/2607.14167)

| Feedback | Qwen2.5-Coder-14B | Llama-3.1-8B |
|---|---|---|
| Raw error | 28% | 16% |
| JSON: location + observed value | 36% | 18% |
| Prose: location + observed + valid alternatives | 70% | 58% |
| JSON: same three | 72% | 58% |

- JSON did use slightly fewer calls than prose (−0.34 and −0.24 per game). The authors say keyed fields remain useful for logging and routing. — [same](https://arxiv.org/abs/2607.14167)
- Limits: this is a *game*, not code, with small models. The HumanEval arm gave no repair opportunities, so the authors do not claim it improves code repair generally. — [same](https://arxiv.org/abs/2607.14167)

**Feedback type in Python and Java repair**
- FeedbackEval (GPT-4o, Claude 3.5, DeepSeek-R1, GLM-4, Qwen2.5): mixed 63.6%, tests 57.9%, minimal 53.1%, compiler 49.2%. Gains fade after two or three rounds. [abstract plus excerpts] — [FeedbackEval](https://arxiv.org/abs/2504.06939)
- Partial replication with a Java extension: on compiler-type errors, compiler feedback fixed 94% (47/50) and a simple "it is wrong" message 92%, not significantly different. GPT-4o and Claude 3.5 Sonnet. [paper, key sections] — [Replication](https://arxiv.org/abs/2609.00362)
- Compiler loops on real translation work: COBOL compile success rose from 41.8% to 95.89% with GPT-4o. [abstract] — [COBOLAssist](https://arxiv.org/abs/2604.03978). C-to-Rust overall success rose from 54% to 80% with GPT-4o. [abstract] — [SafeTrans](https://arxiv.org/abs/2505.10708)

### Inferences
- Keep JSON for tools, but justify it as machine-readable plumbing. Also render the same facts as short text and test both on agents.
- Spend design effort on the message: expected type, actual type, where each came from, and valid alternatives (in-scope names, accepted operations, exact replacement).
- Prefer explicit types on function signatures: inferred errors can land far from the cause. In the Shplait study the reported line missed the injected error in 21 of 60 programs ([source](https://arxiv.org/abs/2606.01522)).
- Any escape hatch such as `any` will likely be used by agents. Omit it or make it loud in review.
- A wrong suggested fix may be worse than none, since some models act on every error shown. Only emit fixes the compiler has checked.
- Feedback value shrinks as models improve, so benefits on small models should not be assumed for frontier ones.

### Gaps
- No study was found that isolates *compiler-suggested fixes* for code, or JSON versus text *compiler* diagnostics, on frontier models.
- No evidence was found on whether stable error codes help a model.

## 3. How do syntax choices affect token cost and accuracy?

### Takeaway
Familiarity matters more than terseness. Dense syntax saves surface tokens, but agent cost is dominated by reasoning and retries. No direct test of braces versus indentation was found.

### Cited Findings
- Stripping indentation, spaces and newlines cut input tokens 24.5% on average with accuracy roughly unchanged (79.1% formatted, 80.0% unformatted Pass@1). Java, C++, C# and Python; ten models including Claude 3.7, Gemini 1.5 and GPT-4o. Savings were much smaller for Python (6.5% input), whose layout is syntax. Fill-in-the-middle completion only. [paper] — [Hidden Cost of Readability](https://arxiv.org/abs/2508.13666)
- Asking for unusual layout can backfire: Gemini 1.5 fell from 67.2% to 11.1% on C++ when told to write unformatted code; GPT-4o saved 27.2% of output tokens without loss in Java, C++ and C#. — [same](https://arxiv.org/abs/2508.13666)
- SimPy, a compact Python grammar, saved 13.5% (CodeLlama) and 10.4% (GPT-4) of tokens. Accuracy was held after training models on it. 2024, older models. [abstract] — [Sun et al., ISSTA 2024](https://arxiv.org/abs/2404.16333)
- Shorter programs were not cheaper to produce: OCaml (216 lines) and Haskell (224) were as short as Ruby (219) but cost $0.58 and $0.74 versus $0.36. [blog-exp, with the flaws noted above] — [Endoh](https://dev.to/mame/which-programming-language-is-best-for-claude-code-508a)
- Claims that very dense languages such as J are best for agents did not hold on larger tasks. [blog-exp] — [Luu](https://danluu.com/pl-tokens/)
- **The familiarity trap.** Given explicit rules that changed familiar operators' meaning, accuracy across 11 frontier models fell by as much as 40–60 points as complexity rose. Swapping meanings hurt far more than using brand-new symbols, which caused only modest loss. The task was predicting program execution, not writing code. [paper] — [PLSemanticsBench, ICML 2026](https://arxiv.org/abs/2510.03415)
- Armin Ronacher argues significant whitespace is harder for agents doing surgical edits, and runs of closing parentheses also cause errors. [opinion] — [A Language For Agents](https://lucumr.pocoo.org/2026/2/9/a-language-for-agents/)
- The Shplait authors saw LLMs struggle with parenthesised code and chose an infix, indentation-based syntax; models could write it once given the manual. [formative observation, not measured] — [Krishnamurthi & Flatt](https://arxiv.org/abs/2606.01522)

### Inferences
- Rule for Sequin: if something looks like Python or TypeScript, it must *mean* the same. If the meaning differs (integer division, equality, mutability, error handling), use visibly different syntax.
- Braces plus a formatter is a reasonable default: whitespace errors become harmless. This rests on opinion and reasoning, not data; both sides have only anecdotes.
- Canonical formatting is justified by smaller diffs and easier human review. Do not claim it improves model accuracy.
- Do not optimise for terseness; it works against human review and shows no proven end-to-end saving.

### Gaps
- No controlled braces-versus-indentation comparison was found. Sequin could test it cheaply with two surface syntaxes over one parser.
- No study of canonical formatting's effect on agent edits, or on human review of agent code, was found.

## 4. Do agents do better acting through code than JSON tool calls?

### Takeaway
Yes for capable recent models, mainly on multi-step work, large fan-out and large intermediate results. Gains on simple calls are small or negative. All the evidence uses Python or similar mainstream languages.

### Cited Findings
- CodeAct (ICML 2024): up to 20% higher success and up to 30% fewer actions than text/JSON actions, across 17 models. 2023–24 models. [abstract plus excerpts] — [CodeAct](https://arxiv.org/abs/2402.01030)
- 2026 test, 14 models, 309 BFCL v4 tasks: code matched or beat JSON in 11 of 14. Sonnet 5 scored 86.1% vs 84.5%; Opus 4.8 tied at 84.8%; GPT-5.6-Sol 82.8% vs 72.2%. GPT-4o, GPT-4.1 and GPT-5.4-mini lost 19.7–26.9 points, mostly from literal `\n` text breaking scripts. [paper] — [Bitter Lesson of Tool Calling](https://arxiv.org/abs/2608.06370)
- Chains of 2–20 calls: Sonnet 5 rose from 80.8% to 96.2% and Opus 4.8 from 80.8% to 94.2%, but Haiku 4.5 fell from 88.5% to 73.1%. n = 52, wide intervals. — [same](https://arxiv.org/abs/2608.06370)
- Code averaged 14.1 points *worse* on parallel categories (partly the `\n` failures). It cost more tokens below about 26 parallel calls. Functions were stubs that returned their arguments, so this tests call formation, not real side effects. — [same](https://arxiv.org/abs/2608.06370)
- Anthropic internal tests: average tokens on complex research tasks fell from 43,588 to 27,297 (37%); knowledge retrieval rose from 25.6% to 28.5% and GAIA from 46.5% to 51.2%. [vendor] — [Advanced tool use](https://www.anthropic.com/engineering/advanced-tool-use)
- Anthropic's 98.7% saving (150,000 to 2,000 tokens) is one illustrative workflow, not an average. The same post warns that running agent code needs sandboxing, resource limits and monitoring. [vendor] — [Code execution with MCP](https://www.anthropic.com/engineering/code-execution-with-mcp)

### Inferences
- This supports the *category* (agents write small programs that call tools) and names Sequin's real competitor: Python with typed tool stubs in a sandbox.
- The sandboxing overhead is where Sequin could win, if capability limits are built into the language.
- Avoid passing Sequin source inside escaped strings; use files or raw blocks. The `\n` failure is a harness bug that could be mistaken for a language weakness.

### Gaps
- No study was found of code actions in a language the model had never seen.
- No head-to-head was found measuring *security* outcomes of capability-limited languages against sandboxed Python for agents.

## 5. How should the Sequin vs Python experiment be designed to be fair?

### Takeaway
Use a paired design: same tasks, models, harness, tools and hidden tests, with ablation arms that separate the language from its docs, types and error messages. Budget roughly 150–300 tasks to detect a 10-point difference. Pre-register "no worse on success, better on safety and review" as the main hypothesis.

### Cited Findings
- Analyse per-task paired differences, and cluster standard errors when tasks are related; clustered errors can be over 3x the naive ones. A worked example needs about 969 questions to detect a 3-point difference at 80% power. [paper] — [Miller, Adding Error Bars to Evals](https://arxiv.org/abs/2411.00640)
- Token costs are heavy-tailed and dominated by the task: problem identity explained 73–97% of variance. Use medians and mixed-effects models with task as a random effect, and count failed runs. — [Wu et al.](https://arxiv.org/abs/2607.22807)
- Harness faults can invent language effects: shared paths, scoring the wrong executable, tests that always pass, visible tests with no holdout, mixed CLI versions. — [Luu](https://danluu.com/pl-tokens/)
- Agents get around the target language by prototyping in or generating from Python — [Wu et al.](https://arxiv.org/abs/2607.22807), [Metaprogramming study](https://arxiv.org/abs/2606.10933). MirrorCode lists imperfect enforcement of the implementation language as a residual weakness — [MirrorCode](https://arxiv.org/abs/2606.30182)
- Translating HumanEval-style tasks keeps comparison easy, and 16 of 100 ClassEval tasks were dropped because they needed Python-only libraries. — [CangjieBench](https://arxiv.org/abs/2603.14501)
- Different tasks can reverse the language ranking, so a few tasks cannot support a general claim. — [Luu](https://danluu.com/pl-tokens/)

### Inferences
**Proposed arms (all original design suggestions)**

| Arm | Isolates |
|---|---|
| A. Python, sandboxed, typed tool stubs | Main baseline |
| B. Python + strict type checker on every edit | Types and feedback without a new language |
| C. TypeScript, sandboxed | Familiar typed language |
| D. Restricted Python subset with the same capabilities as Sequin | Safety limits without new syntax |
| E. Sequin, full | The product |
| F. Sequin, plain-text errors with the same content | JSON format |
| G. Sequin, code and location only | Suggested fixes and detail |
| H. JSON tool calls | Whether code is needed at all |

- If budget is tight, run A, B, D and E first. Beating A but not B or D would mean the benefit is types or restrictions, not Sequin.
- **Equal help:** same prompt budget, tool descriptions and retry limits. Give Python an equal-length cheat sheet for the tool API. Report tokens both with and without the spec, since prompt caching changes its price.
- **Tasks:** agent work Sequin is meant for (calling tools, transforming data, handling failures, permission limits), plus a general set. Have people outside the Sequin team write or approve tasks; exclude any solvable by one built-in in either language. Freeze a hidden set before tuning the spec.
- **Contamination:** Sequin syntax is unseen, but the *algorithms* are not, and Python solutions may be memorised. Write new tasks, avoid HumanEval/MBPP as headline results, and keep Sequin's repository and test solutions private until runs finish. Record model IDs and dates.
- **Enforcement:** remove Python from the Sequin container, or log and report its use separately.
- **Metrics:** primary = hidden-test success within a fixed budget. Secondary = first-try compile and pass rates, repair turns, total input/output tokens and cost per *solved* task, wall time, forbidden-action rate on adversarial tasks, and silent wrong answers.
- **Human review:** a separate blinded study with seeded bugs, measuring detection rate and time. The human-review claim cannot be inferred from agent success.
- **Models:** at least two frontier families plus one mid-tier and one small open model, because results differ sharply by model strength.
- **Runs:** 3–5 per task per arm; average within task, then compare tasks. More repeats do not replace more tasks.
- **Pre-register** hypotheses, exclusions, non-inferiority margin and stopping rule. Correct for multiple comparisons.

**Approximate sample sizes** (researcher's calculation: two-sided 5% test, 80% power, one run per task per arm, normal approximation for paired yes/no outcomes)

| True difference | Paired tasks if arms disagree on 20% / 30% / 40% of tasks | Unpaired tasks per arm (70% baseline) |
|---|---|---|
| 5 points | 620 / 934 / 1,248 | 1,374 |
| 10 points | 149 / 228 / 306 | 353 |
| 15 points | 62 / 97 / 132 | 160 |
| 20 points | — / 51 / 71 | 90 |

- Run a pilot of 30–50 tasks to measure disagreement and catch harness bugs, then set the final size. A 20–30 task experiment can only detect very large effects.
- A "no worse than Python by more than 5 points" claim needs roughly the 5-point row or more.

**Confounds to state openly:** Python's training advantage (a real-world fact, so report it rather than remove it); library breadth; Sequin's authors tuning the spec on test tasks; better error messages in one arm; runtime speed; harness defaults tuned for Python.

**Cheap early tests before building much**
1. Give 2–3 models the draft spec and 30 tasks; measure first-try parse and type-check rates and list foreign-syntax mistakes. Revise the grammar toward what models naturally write.
2. Compare spec lengths (about 1k, 2k, 5k tokens).
3. Compare error formats F and G against E on seeded broken programs.
4. Stop or rethink if arm D matches Sequin.

### Gaps
- No published standard for non-inferiority margins in agent-language comparisons was found; 5 points is a judgement call.
- Realistic disagreement rates between Python and a new language are unknown until a pilot is run.
- Most cited 2026 results are recent preprints with little independent replication.
