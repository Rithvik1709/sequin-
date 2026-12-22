const { spawn } = require("node:child_process");
const fs = require("node:fs");
const path = require("node:path");
const vscode = require("vscode");

const LANGUAGE = "sequin";
let client = null;
let problems = null;
let warned = false;

function program() {
  const chosen = vscode.workspace.getConfiguration("sequin").get("path");
  if (chosen) return chosen;
  if (vscode.workspace.isTrusted) {
    for (const folder of vscode.workspace.workspaceFolders ?? []) {
      for (const build of ["release", "debug"]) {
        const found = path.join(folder.uri.fsPath, "target", build, "sequin");
        if (fs.existsSync(found)) return found;
      }
    }
  }
  return "sequin";
}

class Client {
  constructor(command) {
    this.next = 1;
    this.waiting = new Map();
    this.buffer = Buffer.alloc(0);
    this.closed = false;
    this.child = spawn(command, ["lsp"], { stdio: ["pipe", "pipe", "ignore"] });
    this.child.stdout.on("data", (data) => this.read(data));
    this.child.stdin.on("error", () => {});
    this.child.on("error", () => this.fail());
    this.child.on("exit", () => this.fail());
    this.ready = this.ask("initialize", { processId: process.pid, rootUri: null, capabilities: {} });
    this.ready.then((answer) => {
      if (!answer) return;
      this.tell("initialized", {});
      for (const document of vscode.workspace.textDocuments) this.open(document);
    });
  }

  fail() {
    if (this.closed) return;
    this.closed = true;
    for (const done of this.waiting.values()) done(null);
    this.waiting.clear();
    if (client === this && !warned) {
      warned = true;
      const settings = "Open settings";
      vscode.window
        .showWarningMessage("Sequin could not start, so only colours work. Set the path of the sequin program, then run “Sequin: Restart”.", settings)
        .then((answer) => {
          if (answer === settings) vscode.commands.executeCommand("workbench.action.openSettings", "sequin.path");
        });
    }
  }

  read(data) {
    this.buffer = Buffer.concat([this.buffer, data]);
    for (;;) {
      const end = this.buffer.indexOf("\r\n\r\n");
      if (end < 0) return;
      const length = Number(/content-length: *(\d+)/i.exec(this.buffer.toString("ascii", 0, end))?.[1]);
      if (this.buffer.length < end + 4 + length) return;
      const message = JSON.parse(this.buffer.toString("utf8", end + 4, end + 4 + length));
      this.buffer = this.buffer.subarray(end + 4 + length);
      if (message.method === "textDocument/publishDiagnostics") {
        this.show(message.params);
      } else if (this.waiting.has(message.id)) {
        this.waiting.get(message.id)(message.result ?? null);
        this.waiting.delete(message.id);
      }
    }
  }

  write(message) {
    if (this.closed) return;
    const body = Buffer.from(JSON.stringify({ jsonrpc: "2.0", ...message }));
    this.child.stdin.write(`Content-Length: ${body.length}\r\n\r\n`);
    this.child.stdin.write(body);
  }

  tell(method, params) {
    this.write({ method, params });
  }

  ask(method, params) {
    if (this.closed) return Promise.resolve(null);
    return new Promise((done) => {
      const id = this.next++;
      this.waiting.set(id, done);
      this.write({ id, method, params });
    });
  }

  open(document) {
    if (document.languageId !== LANGUAGE) return;
    this.tell("textDocument/didOpen", {
      textDocument: { uri: document.uri.toString(), languageId: LANGUAGE, version: document.version, text: document.getText() },
    });
  }

  show({ uri, diagnostics }) {
    const target = vscode.Uri.parse(uri);
    if (!vscode.workspace.textDocuments.some((open) => open.uri.toString() === target.toString())) return;
    problems.set(
      target,
      diagnostics.map((found) => {
        const problem = new vscode.Diagnostic(range(found.range), found.message, vscode.DiagnosticSeverity.Error);
        problem.source = found.source;
        problem.code = found.code;
        return problem;
      }),
    );
  }

  stop() {
    this.closed = true;
    this.child.kill();
  }
}

const range = ({ start, end }) => new vscode.Range(start.line, start.character, end.line, end.character);
const at = (document, position) => ({ textDocument: { uri: document.uri.toString() }, position });

async function ask(method, params) {
  if (!client) return null;
  await client.ready;
  return client.ask(method, params);
}

function start() {
  client?.stop();
  problems.clear();
  client = new Client(program());
}

function activate(context) {
  problems = vscode.languages.createDiagnosticCollection(LANGUAGE);
  start();
  const watcher = vscode.workspace.createFileSystemWatcher("**/*.sqn");
  const recheck = () => client.ready.then(() => client.tell("workspace/didChangeWatchedFiles", { changes: [] }));
  const { languages, workspace } = vscode;
  context.subscriptions.push(
    problems,
    watcher,
    watcher.onDidChange(recheck),
    watcher.onDidCreate(recheck),
    watcher.onDidDelete(recheck),
    { dispose: () => client?.stop() },
    vscode.commands.registerCommand("sequin.restart", () => {
      warned = false;
      start();
    }),
    workspace.onDidOpenTextDocument((document) => client.ready.then(() => client.open(document))),
    workspace.onDidChangeTextDocument(({ document }) => {
      if (document.languageId !== LANGUAGE) return;
      client.tell("textDocument/didChange", {
        textDocument: { uri: document.uri.toString(), version: document.version },
        contentChanges: [{ text: document.getText() }],
      });
    }),
    workspace.onDidCloseTextDocument((document) => {
      if (document.languageId !== LANGUAGE) return;
      problems.delete(document.uri);
      client.tell("textDocument/didClose", { textDocument: { uri: document.uri.toString() } });
    }),
    languages.registerCompletionItemProvider(
      LANGUAGE,
      {
        async provideCompletionItems(document, position) {
          const found = (await ask("textDocument/completion", at(document, position))) ?? [];
          return found.map(({ label, kind }, order) => {
            const item = new vscode.CompletionItem(label, kind - 1);
            item.sortText = String(order).padStart(4, "0");
            return item;
          });
        },
      },
      ".",
    ),
    languages.registerHoverProvider(LANGUAGE, {
      async provideHover(document, position) {
        const found = await ask("textDocument/hover", at(document, position));
        return found && new vscode.Hover(new vscode.MarkdownString(found.contents.value));
      },
    }),
    languages.registerDefinitionProvider(LANGUAGE, {
      async provideDefinition(document, position) {
        const found = await ask("textDocument/definition", at(document, position));
        return found && new vscode.Location(vscode.Uri.parse(found.uri), range(found.range));
      },
    }),
    languages.registerDocumentFormattingEditProvider(LANGUAGE, {
      async provideDocumentFormattingEdits(document) {
        const found = (await ask("textDocument/formatting", at(document))) ?? [];
        return found.map((edit) => new vscode.TextEdit(document.validateRange(range(edit.range)), edit.newText));
      },
    }),
    languages.registerDocumentSymbolProvider(LANGUAGE, {
      async provideDocumentSymbols(document) {
        const found = (await ask("textDocument/documentSymbol", at(document))) ?? [];
        return found.map(({ name, kind, range: place }) => new vscode.DocumentSymbol(name, "", kind - 1, range(place), range(place)));
      },
    }),
  );
}

function deactivate() {
  client?.stop();
}

module.exports = { activate, deactivate };
