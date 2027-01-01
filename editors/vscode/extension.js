// VS Code 插件的入口：启动 `x lsp`，把它给出的结果接到编辑器上。
'use strict';

const vscode = require('vscode');
const { Client } = require('./client');

const LANGS = ['x', 'x-pack'];
const X = { language: 'x', scheme: 'file' };

/** 服务器几分钟内反复退出，就不再自动重启。 */
const RESTARTS = 4;
const WINDOW = 3 * 60 * 1000;

let output;
let diagnostics;
let client = null;
let ready = Promise.resolve();
let exits = [];
let config = { path: 'x', trace: false };

function readConfig() {
    const c = vscode.workspace.getConfiguration('x');
    config = { path: c.get('path') || 'x', trace: c.get('trace') === true };
}

const isOurs = (doc) => LANGS.includes(doc.languageId) && doc.uri.scheme === 'file';
const docId = (doc) => ({ uri: doc.uri.toString() });

// ------------------------------------------------------------ 位置和种类的换算

const pos = (p) => ({ line: p.line, character: p.character });
const range = (r) => new vscode.Range(r.start.line, r.start.character, r.end.line, r.end.character);
const location = (l) => new vscode.Location(vscode.Uri.parse(l.uri), range(l.range));
const at = (doc, p) => ({ textDocument: docId(doc), position: pos(p) });
const edit = (e) => new vscode.TextEdit(range(e.range), e.newText);

function markdown(c) {
    return new vscode.MarkdownString(typeof c === 'string' ? c : c.value);
}

/** LSP 的编号从 1 开始，VS Code 的从 0 开始。 */
function diagnostic(d) {
    const out = new vscode.Diagnostic(range(d.range), d.message, d.severity - 1);
    out.code = d.code;
    out.source = d.source;
    return out;
}

function symbol(s) {
    const out = new vscode.DocumentSymbol(s.name || '?', s.detail || '', s.kind - 1, range(s.range), range(s.selectionRange));
    out.children = (s.children || []).map(symbol);
    return out;
}

function completion(i) {
    const out = new vscode.CompletionItem(i.label, i.kind - 1);
    out.sortText = i.sortText;
    out.detail = i.detail;
    if (i.documentation) out.documentation = markdown(i.documentation);
    out.insertText = i.textEdit.newText;
    out.range = range(i.textEdit.range);
    if (i.additionalTextEdits) out.additionalTextEdits = i.additionalTextEdits.map(edit);
    // 选中参数名、字段名以后接着写值，马上再提示一次。
    if (i.textEdit.newText.endsWith(': ')) out.command = { command: 'editor.action.triggerSuggest', title: '' };
    return out;
}

// ------------------------------------------------------------ 服务器

async function start() {
    readConfig();
    const c = new Client(config.path, {
        log: (t) => output.appendLine(t),
        trace: () => config.trace,
        onNotify: (method, params) => {
            if (method === 'textDocument/publishDiagnostics') {
                diagnostics.set(vscode.Uri.parse(params.uri), params.diagnostics.map(diagnostic));
            }
        },
        onExit: (e) => exited(c, e),
    });
    client = c;
    const init = await c.request('initialize', {
        processId: process.pid,
        clientInfo: { name: 'vscode-x' },
        rootUri: null,
        capabilities: { general: { positionEncodings: ['utf-16'] } },
    });
    if (!init) return;
    output.appendLine(`language server started: ${config.path} (${init.serverInfo.version})`);
    c.notify('initialized', {});
    for (const doc of vscode.workspace.textDocuments) opened(doc);
}

function exited(c, error) {
    if (client !== c) return;
    client = null;
    diagnostics.clear();
    if (!error) return;
    output.appendLine(error.message);
    if (error.code === 'ENOENT') {
        const pick = 'Open settings';
        vscode.window.showErrorMessage(`Cannot find the X compiler \`${config.path}\`. Add the directory of x to PATH, or set x.path in the settings.`, pick).then((p) => {
            if (p === pick) vscode.commands.executeCommand('workbench.action.openSettings', 'x.path');
        });
        return;
    }
    const now = Date.now();
    exits = exits.filter((t) => now - t < WINDOW);
    exits.push(now);
    if (exits.length > RESTARTS) {
        const pick = 'Show log';
        vscode.window.showErrorMessage('The X language server keeps stopping, so it was turned off. To try again run the command "X: Restart language server".', pick).then((p) => {
            if (p === pick) output.show();
        });
        return;
    }
    ready = start();
}

async function restart() {
    exits = [];
    const old = client;
    client = null;
    if (old) await old.stop();
    diagnostics.clear();
    ready = start();
    await ready;
}

/** 服务器启动完再发；没有启动起来时得到 null。 */
async function ask(method, params, token) {
    await ready;
    if (!client) return null;
    const r = await client.request(method, params);
    return token && token.isCancellationRequested ? null : r;
}

function opened(doc) {
    if (!client || !isOurs(doc)) return;
    client.notify('textDocument/didOpen', {
        textDocument: { ...docId(doc), languageId: doc.languageId, version: doc.version, text: doc.getText() },
    });
}

// ------------------------------------------------------------ 入口

function activate(context) {
    output = vscode.window.createOutputChannel('X');
    diagnostics = vscode.languages.createDiagnosticCollection('x');
    const watcher = vscode.workspace.createFileSystemWatcher('**/{*.x,x.pack,x.lock}');
    const touched = (uri) => client && client.notify('workspace/didChangeWatchedFiles', { changes: [{ uri: uri.toString(), type: 2 }] });
    const L = vscode.languages;
    context.subscriptions.push(
        output,
        diagnostics,
        watcher,
        watcher.onDidChange(touched),
        watcher.onDidCreate(touched),
        watcher.onDidDelete(touched),
        vscode.commands.registerCommand('x.restartServer', restart),
        vscode.workspace.onDidChangeConfiguration((e) => {
            if (e.affectsConfiguration('x.path')) restart();
            else if (e.affectsConfiguration('x')) readConfig();
        }),
        vscode.workspace.onDidOpenTextDocument(opened),
        vscode.workspace.onDidChangeTextDocument((e) => {
            if (!client || !isOurs(e.document) || e.contentChanges.length === 0) return;
            client.notify('textDocument/didChange', {
                textDocument: { ...docId(e.document), version: e.document.version },
                contentChanges: [{ text: e.document.getText() }],
            });
        }),
        vscode.workspace.onDidSaveTextDocument((doc) => {
            if (client && isOurs(doc)) client.notify('textDocument/didSave', { textDocument: docId(doc) });
        }),
        vscode.workspace.onDidCloseTextDocument((doc) => {
            if (client && isOurs(doc)) client.notify('textDocument/didClose', { textDocument: docId(doc) });
        }),
        L.registerHoverProvider(X, {
            async provideHover(doc, p, token) {
                const r = await ask('textDocument/hover', at(doc, p), token);
                return r && new vscode.Hover(markdown(r.contents), range(r.range));
            },
        }),
        L.registerDefinitionProvider(X, {
            async provideDefinition(doc, p, token) {
                const r = await ask('textDocument/definition', at(doc, p), token);
                return r && location(r);
            },
        }),
        L.registerReferenceProvider(X, {
            async provideReferences(doc, p, context, token) {
                const r = await ask('textDocument/references', { ...at(doc, p), context }, token);
                return r && r.map(location);
            },
        }),
        L.registerDocumentHighlightProvider(X, {
            async provideDocumentHighlights(doc, p, token) {
                const r = await ask('textDocument/documentHighlight', at(doc, p), token);
                return r && r.map((h) => new vscode.DocumentHighlight(range(h.range)));
            },
        }),
        L.registerCompletionItemProvider(
            X,
            {
                async provideCompletionItems(doc, p, token) {
                    const r = await ask('textDocument/completion', at(doc, p), token);
                    return r && new vscode.CompletionList(r.items.map(completion), r.isIncomplete);
                },
            },
            '.',
        ),
        L.registerSignatureHelpProvider(
            X,
            {
                async provideSignatureHelp(doc, p, token) {
                    const r = await ask('textDocument/signatureHelp', at(doc, p), token);
                    if (!r) return null;
                    const out = new vscode.SignatureHelp();
                    out.signatures = r.signatures.map((s) => {
                        const one = new vscode.SignatureInformation(s.label, s.documentation && markdown(s.documentation));
                        one.parameters = s.parameters.map((q) => new vscode.ParameterInformation(q.label));
                        return one;
                    });
                    out.activeSignature = r.activeSignature;
                    out.activeParameter = r.activeParameter;
                    return out;
                },
            },
            '(',
            ',',
        ),
        L.registerDocumentSymbolProvider(X, {
            async provideDocumentSymbols(doc, token) {
                const r = await ask('textDocument/documentSymbol', { textDocument: docId(doc) }, token);
                return r && r.map(symbol);
            },
        }),
        L.registerDocumentFormattingEditProvider(X, {
            async provideDocumentFormattingEdits(doc, options, token) {
                const r = await ask('textDocument/formatting', { textDocument: docId(doc), options }, token);
                return r && r.map(edit);
            },
        }),
        L.registerCodeActionsProvider(
            X,
            {
                async provideCodeActions(doc, r, ctx, token) {
                    const range_ = { start: pos(r.start), end: pos(r.end) };
                    const all = await ask('textDocument/codeAction', { textDocument: docId(doc), range: range_, context: { diagnostics: [] } }, token);
                    return (all || []).map((a) => {
                        const out = new vscode.CodeAction(a.title, vscode.CodeActionKind.QuickFix);
                        out.isPreferred = a.isPreferred;
                        // 用编辑器手里的那个诊断对象，灯泡才会出现在它旁边。
                        out.diagnostics = ctx.diagnostics.filter((d) => a.diagnostics.some((b) => b.code === d.code && range(b.range).isEqual(d.range)));
                        out.edit = new vscode.WorkspaceEdit();
                        for (const [uri, es] of Object.entries(a.edit.changes)) out.edit.set(vscode.Uri.parse(uri), es.map(edit));
                        return out;
                    });
                },
            },
            { providedCodeActionKinds: [vscode.CodeActionKind.QuickFix] },
        ),
    );
    ready = start();
}

async function deactivate() {
    const c = client;
    client = null;
    if (c) await c.stop();
}

module.exports = { activate, deactivate };
