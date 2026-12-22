# Talk: "All Code Is Slop (Except Mine)" by Lauren Tan (SpaceXSI), AI Engineer Code Summit 2026

**Transcript status: obtained in full.** The conference publishes a timestamped transcript, slide text and an edited article at [ai.engineer](https://ai.engineer/talks/O_zcc6Xl12g-all-code-is-slop-except-mine.md) (no login needed). The transcript was read end to end, 0:01–17:14.

How sources are labelled:
- **[Said]** = in the transcript. It is raw auto-captioning ("lit rules" = lint rules, "TA plus" = TLA+, "Graphbot" = Grok Bot), so quotes have obvious caption errors and filler removed.
- **[Slide]** = slide text as transcribed by the conference site. Only the "whenever you correct your agent" slide was also checked against its image.
- **[Site article]** = the conference's edited write-up, not Tan's own words.
- **[pstack]** = Tan's public plugin. Related, but not said in the talk.

Video: published 2026-11-14, 17:31 long, channel AI Engineer ([YouTube](https://www.youtube.com/watch?v=O_zcc6Xl12g)). All timestamp links below go to that video.

**The talk is not about programming languages.** It concerns a TypeScript/React/Electron product. Type systems and compilers get one passing mention (2:17). Everything about Sequin is our inference and sits in the last section.

## What are the talk's main argument, techniques, examples and recommendations?

### Takeaway
Trust in agents comes from their environment, not from supervising them. Make mistakes impossible through API design and architecture first, catch the rest with deterministic checks, then have agents produce verification evidence. Use prose and human review least. Automate only after that works.

### Cited Findings

**Thesis**
- [Said] The engineer's job is now "figuring out how to maintain or even improve the quality of your code while massively increasing your productivity." It is "all about trust… not blind trust, but investing in your agent's environment." Getting there took Tan six months. — [1:08–1:52](https://www.youtube.com/watch?v=O_zcc6Xl12g&t=68s)
- [Slide] "Low trust: most people get stuck here" is a loop where the agent writes, a human checks, and issues go back. In the high-trust loop the agent verifies its own code. — [1:31](https://www.youtube.com/watch?v=O_zcc6Xl12g&t=91s)

**The "poteto pyramid" (inverted; widest = invest most, cost rises toward the tip)** — [slide, 2:07](https://www.youtube.com/watch?v=O_zcc6Xl12g&t=127s)
1. Codebase: good API design, architecture, refactoring
2. Static analysis: lints, types, compilers, tests, CI
3. Verification: formal, runtime
4. Prose: rules, skills, AGENTS.md
5. Human review
- [Said] The first two layers are deterministic. Together they "constrain what agents can do and force them to do the right thing by default." — [2:10](https://www.youtube.com/watch?v=O_zcc6Xl12g&t=130s)
- [Said] Verification finds bugs, checks invariants, and helps check "whether or not the agent understood your goals and your intent." Prose is for "things that require judgment." — [2:32–2:56](https://www.youtube.com/watch?v=O_zcc6Xl12g&t=152s)

**Code is memory**
- [Said] The codebase is one of an agent's largest inputs. When correcting an agent, "think about how you can make that a deterministic check instead of adding another line to your rules," because it is "far more reproducible when it's in code." — [3:01–3:27](https://www.youtube.com/watch?v=O_zcc6Xl12g&t=181s)
- [Said] Workarounds, anti-patterns and deprecated code are "likely to be just copied by the next agent since it looks like the established pattern." — [4:24](https://www.youtube.com/watch?v=O_zcc6Xl12g&t=264s)
- [Slide] "Yes, you should read the code sometimes." — [4:49](https://www.youtube.com/watch?v=O_zcc6Xl12g&t=289s)

**Example 1: remove APIs that need nuance (Dune)**
- [Said] Dune is the team's client framework, "kind of like Next.js for Electron apps"; its interest lies in its constraints and lint rules. "Anything that requires nuance to use well often leads to slop." — [5:00–5:31](https://www.youtube.com/watch?v=O_zcc6Xl12g&t=300s)
- [Said] React's `useEffect` is banned in product code and allowed only in some places inside Dune's APIs. The problem is "categorically eliminated and we never need to catch that during code review again." — [5:34–6:08](https://www.youtube.com/watch?v=O_zcc6Xl12g&t=334s)
- [Slide] Subtitle: "just design better APIs." — [5:24](https://www.youtube.com/watch?v=O_zcc6Xl12g&t=324s)

**Example 2: directory structure as context**
- [Said] In Cursor, agents often imported main-thread code into the renderer, causing long tasks and jank. Dune has top-level directories named for each side; a dependency-graph analyzer and lint rules forbid imports between them. — [6:10–6:54](https://www.youtube.com/watch?v=O_zcc6Xl12g&t=370s)
- [Slide] The ban covers "not even types"; shared types go in `shared/`. In a side project, the filename `tick.hot.ts` signals "runs every tick, no allocations." — [6:28](https://www.youtube.com/watch?v=O_zcc6Xl12g&t=388s)

**Example 3: a quick fix that spread, and the comment ban**
- [Said] Agents use docs, comments, rules and skills "to write down their justifications for not doing the right thing," or treat a small correction as an unbreakable rule. — [6:59–7:19](https://www.youtube.com/watch?v=O_zcc6Xl12g&t=419s)
- [Said] In Cursor, agents used `setTimeout`, `requestAnimationFrame` and `requestIdleCallback` to patch over a clash between VS Code's imperative style and React's declarative style. Comments justified each fix, timers spread, and garbage collection caused lag. — [7:22–8:18](https://www.youtube.com/watch?v=O_zcc6Xl12g&t=442s)
- [Slide] Sep 9: a zero-delay timer fixes a flicker (agent: "it would be a larger change"). Oct 3: copied into a shared module. Oct 17: 183 timers. — [7:27](https://www.youtube.com/watch?v=O_zcc6Xl12g&t=447s)
- [Said] Grok Bot bans "99% of comments": they go stale, humans don't read them, they give agents an "escape hatch," and worst, "they're not enforceable." — [8:20–8:52](https://www.youtube.com/watch?v=O_zcc6Xl12g&t=500s)
- [Slide] Comments fell from 65,824 (Jul 31) to 1,227. — [8:18](https://www.youtube.com/watch?v=O_zcc6Xl12g&t=498s)
- [Said] Instead, lint rules give "very helpful error messages telling the agent to fix the root cause… rather than just patch around it." — [8:56](https://www.youtube.com/watch?v=O_zcc6Xl12g&t=536s)

**The correction rule**
- [Said] Every correction becomes a deterministic check, or the problem is eliminated by better API design or architecture. Eventually "there's nothing left to review and you can just let agents merge most of their own pull requests." — [9:10–9:38](https://www.youtube.com/watch?v=O_zcc6Xl12g&t=550s)
- [Slide] A staircase rises from 7 to 167 between July and Nov 1, footer "lint against it or categorically eliminate the problem." **The chart has no axis label or unit**; "167 lint rules" would be a guess. — [9:28](https://www.youtube.com/watch?v=O_zcc6Xl12g&t=568s)

**Verification**
- [Slide] "Verification is the most important step." — [9:38](https://www.youtube.com/watch?v=O_zcc6Xl12g&t=578s)
- [Said] Code review "has now really shrunk into looking at verification artifacts instead": videos, screenshots, diagrams, formal verification. — [9:49](https://www.youtube.com/watch?v=O_zcc6Xl12g&t=589s)
- [Said] Runtime verification means letting the agent run the code and use human debugging tools such as the Chrome DevTools Protocol. A "feature map" lists features from the user's point of view, giving shared vocabulary. Custom CLIs are reused, which cuts tokens and is testable. — [10:02–10:50](https://www.youtube.com/watch?v=O_zcc6Xl12g&t=602s)
- [Said] TLA+ model-checks major user flows (e.g. notifications across devices); Lean checks algorithms in a custom virtualization library for flicker and jitter. "Still experimenting"; "quite a few bugs" found; "certainly not a silver bullet." — [10:50–11:33](https://www.youtube.com/watch?v=O_zcc6Xl12g&t=650s)
- [Said] Property-based UI testing with the Bombadil library, just started, has caught "a few UI bugs." — [11:35](https://www.youtube.com/watch?v=O_zcc6Xl12g&t=695s)
- [Said] Tan cites a tweet by "Cindy" (Cindy Sridharan per the site): 70% of daily tokens go to verification. Tan says most of their own usage does too. — [11:51–12:20](https://www.youtube.com/watch?v=O_zcc6Xl12g&t=711s)
- [Said] None of the techniques are new; agents cut the cost of tools that were "prohibitively expensive" to understand, write or maintain. — [12:22–12:54](https://www.youtube.com/watch?v=O_zcc6Xl12g&t=742s)
- [Said] The `statechart` skill draws state machines from the user's point of view, "much easier to review alongside the videos and screenshots." — [12:54–13:19](https://www.youtube.com/watch?v=O_zcc6Xl12g&t=774s)

**Reported results (self-reported, not independently verified)**
- [Slide] Tan: 3,127 PRs in October. Team: 10,926 in October, up from 809 in June. — [0:47](https://www.youtube.com/watch?v=O_zcc6Xl12g&t=47s), [13:30](https://www.youtube.com/watch?v=O_zcc6Xl12g&t=810s)
- [Said] About 227 people contributed in October; a stable client ships about daily; reverts are "steady at about half a percent." — [13:36–14:27](https://www.youtube.com/watch?v=O_zcc6Xl12g&t=816s)
- [Site article] A bug fixed in a follow-up PR would escape the revert count. — [ai.engineer](https://ai.engineer/talks/O_zcc6Xl12g-all-code-is-slop-except-mine)
- [Said] Startup, typing, opening and switching chats "all" got faster. — [14:30–14:53](https://www.youtube.com/watch?v=O_zcc6Xl12g&t=870s)
- [Slide] The slide is more mixed. Better: cold launch −39%, long-chat median typing −65%. Worse: cold open of a long chat +8%, window resize +130% (3.0→6.9 ms), idle memory +12%, idle CPU +100% (0.40→0.80%), startup JS+CSS +285% (2.0→7.7 MB). — [14:35](https://www.youtube.com/watch?v=O_zcc6Xl12g&t=875s)

**Recommended order of work**
- [Said] (1) Add a lint rule to stop new occurrences. (2) Clean up the old ones. (3) Make verification strong. (4) Only then automate: if the inner loop produces slop, "automating that loop just produces more slop." — [15:11–15:49](https://www.youtube.com/watch?v=O_zcc6Xl12g&t=911s)
- [Said] Cutting a release now starts a Cursor project that fuzzes the build like a real user, opens fix PRs and automerges them. "Most product code that we land no longer really requires deep human review." — [16:21–16:52](https://www.youtube.com/watch?v=O_zcc6Xl12g&t=981s)

### Inferences
- The evidence is one team's experience, not a controlled comparison. Volume, model improvements and the environment work all changed together, so the talk cannot show which caused the low revert rate.
- PR count and revert rate do not measure escaped bugs.
- Tan works on Grok Bot and recommends it and Cursor in the closing section, so that part is partly promotional.

### Gaps
- No defect rate, false-positive rate for lint rules, or cost figures were given.
- No before/after measure isolates any one technique.

## What related writing, slides, repos or posts expand on it?

### Takeaway
The best companion is Tan's public `pstack` plugin, which writes the same ideas down as concrete rules. It is more explicit than the talk about types and about proving that checks can fail.

### Cited Findings
- [pstack] Linked from the video description, MIT licensed, for Cursor and Claude Code. — [pstack repo](https://github.com/cursor/plugins/tree/main/pstack)
- [pstack] `correct` ranks fixes: architecture, then types ("so the bad state can't be written"), then a lint or CI check "whose error names the file, type, or function to use instead," then tests, with docs last because "nothing fails when an agent skips them." — [correct](https://github.com/cursor/plugins/blob/main/pstack/skills/correct/SKILL.md)
- [pstack] `correct` also says to assume every contributor "sees only the files it opened, copies the nearest example, and takes the shortest path that compiles," and to design so "a change that looks right from one file is right for the whole repo." — [correct](https://github.com/cursor/plugins/blob/main/pstack/skills/correct/SKILL.md)
- [pstack] `correct` on exceptions: they go on the offending line "with a reason, an expiry date, and a human's approval." Each new check must be proven to fail on a real past mistake. — [correct](https://github.com/cursor/plugins/blob/main/pstack/skills/correct/SKILL.md)
- [pstack] Type discipline: "make the compiler reject impossible states, mismatched primitives, and unhandled variants"; give same-primitive arguments distinct types; treat external data as untyped until parsed at the boundary. — [type-system-discipline](https://github.com/cursor/plugins/blob/main/pstack/skills/principle-type-system-discipline/SKILL.md)
- [pstack] Formal verification: "A check that you have never seen fail proves nothing." Show each property failing on a broken variant, do not weaken a property until it passes, state bounds and assumptions, give counterexamples in the code's own words, and rerun with one command. — [create-formal-verification-skill](https://github.com/cursor/plugins/blob/main/pstack/skills/create-formal-verification-skill/SKILL.md)
- [pstack] Runtime verification: exercise the real user path, capture the action and resulting state, verify side effects, and check what a dry-run actually skips rather than trusting its name. — [create-verification-skill](https://github.com/cursor/plugins/blob/main/pstack/skills/create-verification-skill/SKILL.md)
- [pstack] `statechart` checks a TLA+ model or Lean 4 proof, draws it as Mermaid in plain words, and reports the shortest path to each TLA+ violation. — [statechart](https://github.com/cursor/plugins/blob/main/pstack/skills/statechart/SKILL.md)
- [Secondary] A third-party blog covers an earlier, different talk by Tan (about 38 minutes, livestream) with similar claims and notes that the PR figures are self-reported and that Dune has no public documentation. It attributes to Tan: "agents love shortcuts, so make the shortcut the correct path." Not in this talk; not checked against the original. — [redreamality.com](https://redreamality.com/blog/lauren-tan-poteto-trust-before-parallel/)

### Inferences
- pstack changes often. The files were read on 2026-12-22 and may be newer than the talk.

### Gaps
- Tan's [companion X post](https://x.com/poteto/status/2102050467505430555/) could not be opened (HTTP 402). An explainer at [theneuron.ai](https://www.theneuron.ai/explainer-articles/pstack-explained-lauren-tans-system-for-trustworthy-ai-agents/) returned 403.
- No standalone slide deck and no public Dune source were found. Slide text and images are on the conference page.

## Which points bear on language design, compiler feedback, verification, or human review?

### Takeaway
Four points carry over most directly: remove constructs that need nuance, make diagnostics name the root-cause fix, make checks cheap and runnable by the agent, and give humans evidence of behaviour rather than only code.

### Cited Findings

| Area | What the talk says | Where |
|---|---|---|
| Language/API design | "Anything that requires nuance to use well often leads to slop" | [5:28](https://www.youtube.com/watch?v=O_zcc6Xl12g&t=328s) |
| Language/API design | Keep a risky primitive inside the framework and ban it in product code | [5:53](https://www.youtube.com/watch?v=O_zcc6Xl12g&t=353s) |
| Module system | Boundaries are named in the path and enforced by tooling | [6:28](https://www.youtube.com/watch?v=O_zcc6Xl12g&t=388s) |
| Compiler feedback | Error messages direct the agent to the root cause, not a patch | [8:56](https://www.youtube.com/watch?v=O_zcc6Xl12g&t=536s) |
| Comments | Not enforceable, go stale, serve as an escape hatch | [8:25](https://www.youtube.com/watch?v=O_zcc6Xl12g&t=505s) |
| Verification | Agent runs the code itself through a reusable CLI | [10:06](https://www.youtube.com/watch?v=O_zcc6Xl12g&t=606s) |
| Verification | Formal methods help but are "not a silver bullet" | [11:25](https://www.youtube.com/watch?v=O_zcc6Xl12g&t=685s) |
| Human review | Review shifts to artifacts; state diagrams are easier to review | [9:49](https://www.youtube.com/watch?v=O_zcc6Xl12g&t=589s), [13:04](https://www.youtube.com/watch?v=O_zcc6Xl12g&t=784s) |

### Inferences
- See the next section.

### Gaps
- The talk does not discuss new languages, how well models write unfamiliar syntax, type-system features, diagnostic formats, sandboxing, permissions or effects. It is not evidence for or against any of these.

## What this implies for Sequin (our inferences, not claims from the talk)

### Takeaway
The talk supports a small, strict language with one obvious way to do each thing, errors that name the fix, and a built-in evidence report for reviewers. It also raises a challenge: this team got its results by constraining an existing language, so Sequin must show what a new language adds.

### Cited Findings
- None. Each inference below names the talk or pstack point it rests on; sources are linked above.

### Inferences

**Suggested for the first version**
1. **Leave out what needs nuance.** Apply the `useEffect` test to each feature: if using it well takes judgment, omit it or keep it inside the standard library. (5:28, 5:53)
2. **Make each diagnostic teach the root-cause fix.** Include a stable code, the location, the cause, the preferred construct, and a warning against the common wrong patch. (8:56; pstack `correct`)
3. **Make the bad state unwritable before linting for it.** Exhaustive matching, distinct types for same-primitive values, and mandatory parsing of external data fit a small statically typed language. (pstack type discipline; the talk only names "type systems")
4. **Ship one fast command that checks, tests and runs a program**, with output an agent can read. (10:06, 10:37)
5. **Produce a review report for humans.** Show what the program did: inputs, outputs, side effects, checks passed and what was not checked. (9:49)
6. **Keep official examples and the standard library pristine.** Agents copy what they see, and Sequin has little other code to copy. (4:24)

**Worth considering later**
7. **Checked contracts instead of explanatory comments.** Prefer preconditions, postconditions or invariants the compiler or runtime enforces. A full comment ban is one team's choice; since humans review Sequin, a short enforced "intent" field may suit better. (8:20–8:52)
8. **Explicit, visible exceptions.** If there is an escape hatch, require a reason, an expiry and human approval, and list each use in the report. (pstack `correct`)
9. **Boundaries in the module system.** Let the compiler enforce which modules may import which. (6:28)
10. **Property-based tests first, then state-machine diagrams, then formal proofs.** Tan calls the formal and property-based work early. (11:14–11:46, 13:04)
11. **Grow rules from observed mistakes.** Log agents' repeated errors and turn each into a language change, type rule or diagnostic, proven to fail on the original mistake. (9:10; pstack `correct`)

**Cautions**
- **Do not cite this talk as proof that agents need a new language.** Compare Sequin with a constrained subset of an existing language on the same tasks.
- **Do not reduce human review on the strength of the 0.5% revert rate.** It misses bugs fixed forward, and Tan's team relied on months of prior investment.
- **Measure regressions as well as wins.** The team's own slide shows several costs rising while the headline numbers improved.

### Gaps
- Whether these choices help agents write correct Sequin is untested and needs an evaluation.
