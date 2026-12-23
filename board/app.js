const COLUMNS = [
  ["needs_you", "Needs you", "Nothing is waiting for you."],
  ["todo", "To do", "No tasks planned."],
  ["working", "Working", "No agents are running."],
  ["review", "Ready to review", "No changes to review."],
  ["merged", "Merged", "Nothing merged yet."],
];

const REFRESH = 2000;
const element = (id) => document.getElementById(id);
const state = { board: null, shown: new Map(), alerted: null, detail: null, drafts: new Map(), offset: 0 };

class RequestError extends Error {
  constructor(status, message) {
    super(message);
    this.status = status;
  }
}

async function request(path, body) {
  const options = body === undefined
    ? {}
    : {
        method: "POST",
        headers: { "content-type": "application/json", "x-sequin": "1" },
        body: JSON.stringify(body),
      };
  let response;
  try {
    response = await fetch(path, options);
  } catch {
    throw new RequestError(0, "The host is not answering. Check that sequin-host is still running.");
  }
  const reply = await response.json().catch(() => ({}));
  if (!response.ok) throw new RequestError(response.status, reply.error ?? "Something went wrong.");
  return reply;
}

function make(tag, properties = {}, ...children) {
  const node = document.createElement(tag);
  for (const [name, value] of Object.entries(properties)) {
    if (name === "data") Object.assign(node.dataset, value);
    else node[name] = value;
  }
  node.append(...children.flat().filter((child) => child !== null && child !== undefined && child !== false));
  return node;
}

function banner(message) {
  element("banner").textContent = message;
  element("banner").hidden = !message;
}

function button(label, run, className = "") {
  const node = make("button", { type: "button", textContent: label, className });
  node.addEventListener("click", async () => {
    node.disabled = true;
    try {
      await run();
      banner("");
    } catch (error) {
      if (element("detail").open) showDetailError(error.message);
      else banner(error.message);
    } finally {
      node.disabled = false;
      await refresh();
    }
  });
  return node;
}

function duration(seconds) {
  if (seconds < 60) return `${Math.max(0, seconds)}s`;
  const minutes = Math.floor(seconds / 60);
  return minutes < 60 ? `${minutes}m` : `${Math.floor(minutes / 60)}h ${minutes % 60}m`;
}

function money(task) {
  if (task.cost === null) return null;
  try {
    return new Intl.NumberFormat(undefined, { style: "currency", currency: task.currency }).format(task.cost);
  } catch {
    return `${task.cost} ${task.currency}`;
  }
}

function plural(count, one, many = `${one}s`) {
  return `${count} ${count === 1 ? one : many}`;
}

function disc(name, working = false) {
  const place = Math.max(0, state.board.agents.findIndex((agent) => agent.name === name));
  return make("i", { className: `disc shade-${place % 6}${working ? " working" : ""}`, ariaHidden: "true" });
}

function gains(change) {
  const items = change.report.files.flatMap((file) =>
    file.gained.map((gain) =>
      make("li", {}, `${gain.meaning} `, make("span", { className: "meta", textContent: `${file.path}: ${gain.functions.join(", ")}` })),
    ),
  );
  if (!items.length) return null;
  const heading = change.needs_approval ? "Wants new access" : `New access approved by ${change.approved_by}`;
  return make("div", { className: "gains" }, make("strong", { textContent: heading }), make("ul", {}, items));
}

function tests(report) {
  const { state: result, passed, failures } = report.tests;
  if (result === "passed") return make("p", { className: "good mark", textContent: `${plural(passed, "test")} passed` });
  if (result === "failed") return make("p", { className: "bad mark", textContent: `${plural(failures.length, "test problem")}` });
  if (result === "not_run") return make("p", { className: "bad mark", textContent: `Tests not run: ${failures[0]}` });
  return make("p", { className: "muted mark", textContent: "No Sequin tests" });
}

function unchecked(report) {
  if (!report.not_checked.length) return null;
  return make("p", { className: "muted mark", textContent: `${plural(report.not_checked.length, "file")} to read yourself (not Sequin)` });
}

function question(task, asked) {
  return make(
    "div",
    { className: "question" },
    make("strong", { textContent: asked.title }),
    asked.details.filter(({ text }) => text !== asked.title).map(({ name, text }) =>
      make("div", {}, make("p", { className: "meta", textContent: name.replaceAll("_", " ") }), make("pre", { textContent: text, tabIndex: 0 })),
    ),
    make(
      "div",
      { className: "actions" },
      asked.options.map((option) =>
        button(
          option.name,
          () => request(`/api/tasks/${task.id}/answer`, { question: asked.id, option: option.id }),
          option.kind === "allow_once" ? "primary" : option.kind.startsWith("reject") ? "danger" : "",
        ),
      ),
    ),
  );
}

function taskActions(task) {
  if (["todo", "stopped", "failed", "limit"].includes(task.status)) {
    const label = { todo: "Start", limit: "Continue" }[task.status] ?? "Try again";
    return [button(label, () => request(`/api/tasks/${task.id}/start`, {}), "primary")];
  }
  if (task.status === "working") return [button("Stop", () => request(`/api/tasks/${task.id}/stop`, {}), "danger")];
  return [];
}

function cardActions(card) {
  const { task, change } = card;
  const actions = task ? taskActions(task) : [];
  if (change?.status === "open" && task?.status !== "working") {
    actions.push(button("Review", () => openDetail(card.key), actions.length ? "" : "primary"));
  }
  return actions.length ? make("div", { className: "actions" }, actions) : null;
}

function renderCard(card) {
  const { task, change, column } = card;
  const title = make("button", { type: "button", textContent: task?.title ?? change.branch });
  title.addEventListener("click", () => openDetail(card.key));
  const elapsed = make("span", { className: "elapsed" });
  if (task?.started_at) {
    elapsed.dataset.from = task.started_at;
    if (task.finished_at) elapsed.dataset.to = task.finished_at;
  }
  const open = change?.status === "open" && task?.status !== "working";
  const working = column === "working";
  const node = make(
    "article",
    { className: "card", data: { key: card.key } },
    make(
      "p",
      { className: "who" },
      task ? disc(task.agent, working) : null,
      make("b", { textContent: task?.agent ?? "Pushed branch" }),
      make("span", { textContent: `in ${task?.repo ?? change.repo}` }),
      make("span", { className: "facts" }, elapsed, task && money(task) ? make("span", { textContent: money(task) }) : null),
    ),
    make("h3", {}, title),
    card.handed_over_by
      ? make("p", { className: "meta", textContent: `Handed over by ${card.handed_over_by.agent} (task ${card.handed_over_by.task})` })
      : null,
    task?.step && !card.questions.length ? make("p", { className: "step", textContent: task.step }) : null,
    task?.note ? make("p", { className: task.status === "failed" ? "bad" : "note", textContent: task.note }) : null,
    card.questions.map((asked) => question(task, asked)),
    open ? gains(change) : null,
    open
      ? change.blockers
          .filter((blocker) => blocker !== "new permissions need approval" && !blocker.startsWith("tests"))
          .map((blocker) => make("p", { className: "bad mark", textContent: blocker }))
      : null,
    open ? tests(change.report) : null,
    open ? unchecked(change.report) : null,
    open
      ? change.overlaps.map((overlap) =>
          make("p", { className: "bad mark", textContent: `Also edited on ${overlap.branch}: ${overlap.files.join(", ")}` }),
        )
      : null,
    card.picked_up
      ? make("p", { className: "chat" }, make("b", { textContent: `Picked up from ${card.picked_up.author}: ` }), card.picked_up.text.slice(0, 200))
      : null,
    card.message
      ? make("p", { className: "chat" }, make("b", { textContent: `${card.message.from_agent} to ${card.message.to_agent}: ` }), card.message.text)
      : null,
    change?.merged_by ? make("p", { className: "meta", textContent: `Merged by ${change.merged_by}` }) : null,
    cardActions(card),
  );
  node.style.viewTransitionName = card.key;
  return node;
}

function buildColumns() {
  element("board").replaceChildren(
    ...COLUMNS.filter(([name]) => name !== "needs_you").map(([name, label]) =>
      make(
        "section",
        { className: "column", data: { column: name } },
        make("h2", { id: `column-${name}` }, label, make("span")),
        make("div", { className: "cards" }),
      ),
    ),
  );
  for (const section of element("board").children) {
    section.setAttribute("aria-labelledby", `column-${section.dataset.column}`);
  }
}

function needsHeading(count) {
  if (!state.board.repos.length) return "Start by creating a repository";
  if (!count) return "Nothing needs you right now";
  return `${plural(count, "thing needs", "things need")} you`;
}

async function renderBoard() {
  if (!element("board").children.length) buildColumns();
  const updates = [];
  for (const [name, , empty] of COLUMNS) {
    const cards = state.board.cards.filter((card) => card.column === name);
    const top = name === "needs_you";
    const section = top ? element("needs") : document.querySelector(`.column[data-column="${name}"]`);
    const heading = top ? needsHeading(cards.length) : `${cards.length}`;
    const label = section.querySelector(top ? "h2" : "h2 span");
    if (label.textContent !== heading) label.textContent = heading;
    const list = section.querySelector(".cards");
    const wanted = cards.map((card) => {
      const text = JSON.stringify(card);
      const shown = state.shown.get(card.key);
      if (shown?.text === text) return shown.node;
      const node = renderCard(card);
      state.shown.set(card.key, { text, node });
      return node;
    });
    if (top && !state.board.repos.length) {
      wanted.push(state.welcome ??= button("New repository", async () => element("repo-dialog").showModal(), "primary"));
    } else if (!wanted.length && !top) {
      const old = list.querySelector(".empty");
      wanted.push(old ?? make("p", { className: "empty", textContent: empty }));
    }
    const same = wanted.length === list.children.length && wanted.every((node, index) => node === list.children[index]);
    const keys = (nodes) => nodes.map((node) => node.dataset.key).join();
    if (!same) updates.push({ list, wanted, moved: keys([...list.children]) !== keys(wanted) });
  }
  const apply = () => updates.forEach(({ list, wanted }) => list.replaceChildren(...wanted));
  const calm = matchMedia("(prefers-reduced-motion: reduce)").matches || document.querySelector("dialog[open]");
  if (state.drawn && !calm && !document.hidden && document.startViewTransition && updates.some(({ moved }) => moved)) {
    await document.startViewTransition(apply).updateCallbackDone;
  } else {
    apply();
  }
  state.drawn = true;
}

function tick() {
  const now = Date.now() / 1000 + state.offset;
  for (const node of document.querySelectorAll(".elapsed[data-from]")) {
    const text = `${duration(Math.floor((node.dataset.to ?? now) - node.dataset.from))}`;
    if (node.textContent !== text) node.textContent = text;
  }
}

function summarise() {
  const { cards, open_changes: open, review_limit: limit, sandboxed } = state.board;
  const waiting = cards.filter((card) => card.column === "needs_you");
  const text = [
    `${open} of ${limit} open changes`,
    sandboxed ? null : "agents run without a sandbox",
  ].filter(Boolean).join(" · ");
  if (element("summary").textContent !== text) element("summary").textContent = text;
  document.title = waiting.length ? `(${waiting.length}) Sequin` : "Sequin";
  const signals = new Set(waiting.map((card) => `${card.key}:${card.questions.map((asked) => asked.id)}:${card.change?.report.fingerprint}:${card.task?.status}`));
  if (state.alerted && "Notification" in window && Notification.permission === "granted" && document.hidden) {
    for (const card of waiting) {
      const signal = [...signals].find((entry) => entry.startsWith(`${card.key}:`));
      if (!state.alerted.has(signal)) {
        const body = card.questions[0]?.title ?? card.task?.note ?? "";
        new Notification(card.task?.title ?? card.change.branch, { body: body || "Ready for your decision", tag: card.key });
      }
    }
  }
  state.alerted = signals;
  element("notify").hidden = !("Notification" in window) || Notification.permission !== "default";
}

function fillChoices() {
  const { repos, agents, limits } = state.board;
  element("task-dialog").querySelector("[name=max_minutes]").placeholder = limits.minutes;
  element("task-dialog").querySelector("[name=max_cost]").placeholder = limits.cost;
  for (const [name, options] of [["repo", repos], ["agent", agents.map((agent) => agent.name)]]) {
    const select = document.querySelector(`#task-dialog select[name="${name}"]`);
    const current = [...select.options].map((option) => option.value);
    if (current.join() !== options.join()) {
      select.replaceChildren(...options.map((option) => make("option", { value: option, textContent: option })));
    }
  }
}

function renderPosts() {
  const { posts, agents } = state.board;
  const text = JSON.stringify([posts, agents]);
  if (state.posts === text) return;
  state.posts = text;
  element("posts").hidden = !posts.length;
  element("posts").replaceChildren(
    ...posts.map((post) =>
      make(
        "div",
        { className: "post" },
        make("p", {}, make("b", { textContent: `${post.author} to any agent in ${post.repo}: ` }), post.text),
        make(
          "div",
          { className: "actions" },
          agents.map((agent) => button(`Start ${agent.name} on this`, () => request(`/api/posts/${post.id}/start`, { agent: agent.name }))),
          button("Remove", () => request(`/api/posts/${post.id}/remove`, {}), "danger"),
        ),
      ),
    ),
  );
}

function fillRecipients() {
  const select = element("post-to");
  const choices = [
    ...state.board.repos.map((repo) => [`repo:${repo}`, `Any agent in ${repo}`]),
    ...state.board.cards
      .filter((card) => card.task && !["merged", "closed"].includes(card.column))
      .map((card) => [`task:${card.task.id}`, `${card.task.agent}: ${card.task.title.slice(0, 50)}`]),
  ];
  const text = JSON.stringify(choices);
  if (select.dataset.choices === text || document.activeElement === select) return;
  const chosen = select.value;
  select.dataset.choices = text;
  select.replaceChildren(...choices.map(([value, label]) => make("option", { value, textContent: label })));
  if (choices.some(([value]) => value === chosen)) select.value = chosen;
}

function patchLines(lines) {
  return lines.map((line) => {
    const kind = line.startsWith("+") ? "add" : line.startsWith("-") ? "remove" : line.startsWith("@@") ? "place" : "";
    return make("span", { className: kind, textContent: `${line}\n` });
  });
}

function patchFiles(patch) {
  if (!patch.trim()) return [make("p", { className: "muted", textContent: "No file contents changed." })];
  const files = patch.replace(/\n$/, "").split(/^(?=diff --git )/m);
  return files.map((text) => {
    const lines = text.replace(/\n$/, "").split("\n");
    if (!lines[0].startsWith("diff --git ")) return make("pre", { className: "patch", tabIndex: 0 }, patchLines(lines));
    const names = lines[0].slice("diff --git ".length);
    const half = (names.length - 1) / 2;
    const [before, after] = [names.slice(0, half), names.slice(half + 1)];
    const name = before.replace("a/", "b/") === after ? before.replace("a/", "").replaceAll('"', "") : names;
    const start = lines.findIndex((line) => line.startsWith("@@"));
    const head = lines.slice(1, start < 0 ? undefined : start);
    const code = start < 0 ? [] : lines.slice(start);
    const kept = head.filter((line) => !/^(index |--- |\+\+\+ |new file mode 100644|deleted file mode 100644)/.test(line));
    const count = (sign) => code.filter((line) => line.startsWith(sign)).length;
    const state = head.some((line) => line.startsWith("new file")) ? "New file" : head.some((line) => line.startsWith("deleted file")) ? "Deleted" : null;
    return make(
      "details",
      { className: "file", open: true },
      make(
        "summary",
        {},
        make("span", { className: "mono", textContent: name }),
        state ? make("span", { className: "meta", textContent: state }) : null,
        make("span", { className: "good", textContent: `+${count("+")}` }),
        make("span", { className: "bad", textContent: `−${count("-")}` }),
      ),
      make("pre", { className: "patch", tabIndex: 0 }, patchLines([...kept, ...code])),
    );
  });
}

function showDetailError(message) {
  const node = element("detail-body").querySelector(".error");
  if (node) node.textContent = message;
}

function reviewActions(card) {
  const { change } = card;
  const { report } = change;
  if (change.status !== "open") return [];
  const actions = [];
  if (change.needs_approval) {
    actions.push(button("Approve new access", () => request(`/api/changes/${change.id}/approve`, { fingerprint: report.fingerprint }), "primary"));
  }
  const merge = button("Merge", () => request(`/api/changes/${change.id}/merge`, { head: change.head }), change.blockers.length ? "" : "primary");
  const buttons = [...actions, merge, button("Close without merging", () => request(`/api/changes/${change.id}/close`, {}), "danger")];
  if (change.blockers.length) {
    merge.disabled = true;
    buttons.unshift(make("p", { className: "meta", textContent: `Before merging: ${change.blockers.join("; ")}` }));
  }
  return buttons;
}

function reviewSection(change, patch) {
  const { report } = change;
  return [
    make(
      "section",
      {},
      make("h3", { textContent: "Checks" }),
      gains(change) ?? make("p", { className: "good mark", textContent: "No new access in Sequin files" }),
      report.files.flatMap((file) => file.lost.map((lost) => make("p", { className: "muted mark", textContent: `${file.path} can no longer ${lost.meaning}` }))),
      report.files.flatMap((file) => file.problems.map((problem) => make("pre", { className: "bad", textContent: `${file.path}:${problem}` }))),
      report.conflicts.length ? make("p", { className: "bad mark", textContent: `Conflicts with main: ${report.conflicts.join(", ")}` }) : null,
      tests(report),
      report.tests.failures.map((failure) => make("pre", { textContent: failure })),
      report.not_checked.length
        ? make("div", {}, make("p", { className: "muted mark", textContent: "Not checked for access, so read these yourself:" }), make("ul", {}, report.not_checked.map((path) => make("li", { className: "mono", textContent: path }))))
        : null,
    ),
    make("section", {}, make("h3", { textContent: "Code" }), patchFiles(patch)),
  ];
}

function messageForm(task) {
  const input = make("textarea", { name: "text", rows: 2, required: true });
  const form = make(
    "form",
    {},
    make("label", {}, task.status === "working" ? "Message this agent (it reads this after its current turn)" : "Ask for more work on this branch", input),
    make("footer", {}, make("button", { textContent: "Send" })),
  );
  form.addEventListener("submit", async (event) => {
    event.preventDefault();
    try {
      const shared = input.value.match(/^\/board\s+([^]+)/);
      if (shared) await request("/api/posts", { repo: task.repo, text: shared[1] });
      else await request(`/api/tasks/${task.id}/message`, { text: input.value });
      input.value = "";
      state.drafts.delete(`task-${task.id}`);
      showDetailError("");
      await refresh();
    } catch (error) {
      showDetailError(error.message);
    }
  });
  return form;
}

function logLines(events) {
  const names = { agent: "Agent", you: "You", tool: "Step", question: "Asked", status: "Status", sent: "Sent", received: "Received", handover: "Handed over", picked_up: "Picked up" };
  const clock = new Intl.DateTimeFormat(undefined, { hour: "2-digit", minute: "2-digit" });
  return events.map((event) =>
    make(
      "p",
      { data: { kind: event.kind } },
      make("time", { textContent: clock.format(event.at * 1000) }),
      make("b", { textContent: names[event.kind] ?? event.kind }),
      make("span", { textContent: event.text }),
    ),
  );
}

async function openDetail(key) {
  state.detail = { key, text: "" };
  await renderDetail();
  if (!element("detail").open) element("detail").showModal();
}

async function renderDetail() {
  const { key } = state.detail;
  const card = state.board.cards.find((entry) => entry.key === key);
  if (!card) return;
  const [task, change] = await Promise.all([
    card.task ? request(`/api/tasks/${card.task.id}`) : null,
    card.change ? request(`/api/changes/${card.change.id}`) : null,
  ]);
  const text = JSON.stringify([card.column, card.questions, task?.task.status, change]);
  if (!state.detail || state.detail.key !== key) return;
  if (state.detail.text !== text) {
    state.detail.text = text;
    const close = make("button", { type: "button", textContent: "Close", className: "quiet" });
    close.addEventListener("click", () => element("detail").close());
    const about = card.task;
    const actions = change && about?.status !== "working" ? reviewActions({ ...card, change: change.change }) : [];
    if (about) actions.push(...taskActions(about));
    element("detail-body").replaceChildren(
      make(
        "div",
        { className: "title-row" },
        make(
          "div",
          {},
          make("p", { className: "who" }, about ? disc(about.agent) : null, make("b", { textContent: about?.agent ?? "Pushed branch" }), make("span", { textContent: `in ${about?.repo ?? card.change.repo}` })),
          make("h2", { id: "detail-heading", textContent: about?.title ?? card.change.branch }),
        ),
        close,
      ),
      make(
        "div",
        { className: "detail-main" },
        make("p", { className: "error", role: "alert" }),
        about?.note ? make("p", { className: about.status === "failed" ? "bad" : "note", textContent: about.note }) : null,
        card.questions.map((asked) => question(about, asked)),
        about?.prompt ? make("p", { className: "prompt", textContent: about.prompt }) : null,
        make(
          "p",
          { className: "meta" },
          [
            card.change?.branch,
            about && !["merged", "closed"].includes(card.column) ? `stops after ${plural(card.limits.minutes, "minute")} of work or $${card.limits.cost}` : null,
          ].filter(Boolean).join(" · "),
        ),
        change ? reviewSection(change.change, change.patch) : null,
        task ? make("section", {}, make("h3", { textContent: "Activity" }), make("div", { className: "log", tabIndex: 0 }), card.column === "merged" ? null : messageForm(task.task)) : null,
      ),
      ...(actions.length ? [make("div", { className: "actions foot" }, actions)] : []),
    );
    const input = element("detail-body").querySelector("textarea");
    if (input) {
      input.value = state.drafts.get(key) ?? "";
      input.addEventListener("input", () => state.drafts.set(key, input.value));
    }
  }
  const log = element("detail-body").querySelector(".log");
  if (log && log.dataset.count !== `${task.events.length}:${task.events.at(-1)?.at}`) {
    log.dataset.count = `${task.events.length}:${task.events.at(-1)?.at}`;
    log.replaceChildren(...logLines(task.events));
    log.scrollTop = log.scrollHeight;
  }
}

async function refresh() {
  try {
    state.board = await request("/api/board");
  } catch (error) {
    if (error.status === 401) signedOut();
    else banner(error.message);
    return;
  }
  if (element("banner").textContent.startsWith("The host is not answering")) banner("");
  state.offset = state.board.now - Date.now() / 1000;
  element("sign-in").hidden = true;
  element("workspace").hidden = false;
  element("post-form").hidden = !state.board.repos.length;
  await renderBoard();
  tick();
  summarise();
  fillChoices();
  renderPosts();
  fillRecipients();
  if (element("detail").open) await renderDetail().catch((error) => showDetailError(error.message));
}

function signedOut() {
  state.board = null;
  state.shown.clear();
  state.drawn = false;
  state.alerted = null;
  element("detail").close();
  element("workspace").hidden = true;
  element("sign-in").hidden = false;
}

async function loop() {
  if (!element("workspace").hidden || state.board === null) {
    if (element("sign-in").hidden) await refresh();
  }
  setTimeout(loop, REFRESH);
}

element("login-form").addEventListener("submit", async (event) => {
  event.preventDefault();
  const form = event.currentTarget;
  const error = form.querySelector(".error");
  error.textContent = "";
  try {
    await request("/api/login", { token: form.elements.token.value });
    form.reset();
    await refresh();
  } catch (problem) {
    error.textContent = problem.message;
  }
});

element("post-form").addEventListener("submit", async (event) => {
  event.preventDefault();
  const form = event.currentTarget;
  const input = form.elements.text;
  const [kind, target] = form.elements.to.value.split(":");
  const shared = input.value.match(/^\/board\s+([^]+)/);
  const text = shared ? shared[1] : input.value;
  const own = state.board.cards.find((card) => String(card.task?.id) === target);
  try {
    if (kind === "repo" || shared) await request("/api/posts", { repo: kind === "repo" ? target : own.task.repo, text });
    else await request(`/api/tasks/${target}/message`, { text });
    input.value = "";
    banner("");
    await refresh();
  } catch (error) {
    banner(error.message);
  }
});

document.addEventListener("keydown", (event) => {
  const typing = event.target.closest("input, textarea, select, dialog");
  if (event.key !== "/" || typing || event.metaKey || event.ctrlKey || element("workspace").hidden) return;
  event.preventDefault();
  element("post-text").focus();
});

element("sign-out").addEventListener("click", async () => {
  await request("/api/logout", {}).catch(() => {});
  signedOut();
});

element("notify").addEventListener("click", async () => {
  await Notification.requestPermission();
  summarise();
});

for (const opener of document.querySelectorAll("[data-open]")) {
  opener.addEventListener("click", () => {
    const dialog = element(opener.dataset.open);
    if (element("menu").matches(":popover-open")) element("menu").hidePopover();
    dialog.querySelector(".error").textContent = "";
    dialog.showModal();
  });
}

for (const closer of document.querySelectorAll("[data-close]")) {
  closer.addEventListener("click", () => closer.closest("dialog").close());
}

element("detail").addEventListener("click", (event) => {
  if (event.target !== element("detail") || "closedBy" in HTMLDialogElement.prototype) return;
  const box = element("detail").getBoundingClientRect();
  if (event.clientX < box.left) element("detail").close();
});

element("detail").addEventListener("close", () => {
  state.detail = null;
});

for (const form of document.querySelectorAll("form[data-action]")) {
  form.addEventListener("submit", async (event) => {
    event.preventDefault();
    const submit = form.querySelector("button.primary");
    const values = Object.fromEntries(new FormData(form));
    const startNow = values.start === "on";
    delete values.start;
    for (const name of ["max_minutes", "max_cost"]) {
      if (name in values) values[name] = values[name] ? Number(values[name]) : null;
    }
    if ("command" in values) {
      values.command = values.command.split("\n").map((word) => word.trim()).filter(Boolean);
    }
    submit.disabled = true;
    try {
      const created = await request(form.dataset.action, values);
      form.closest("dialog").close();
      form.reset();
      banner("");
      if (startNow) await request(`/api/tasks/${created.id}/start`, {}).catch((error) => banner(error.message));
      await refresh();
    } catch (error) {
      form.querySelector(".error").textContent = error.message;
    } finally {
      submit.disabled = false;
    }
  });
}

setInterval(tick, 1000);
loop();
