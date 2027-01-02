//! 处理编辑器发来的消息。
//!
//! 读消息的线程只管读，主线程依次处理。改动之后稍等一下再检查，免得每敲一个字都查一遍；
//! 悬停、补全等请求马上处理，用的是另一份"有错误也尽量分析"的结果。

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use x_sema::load::{normalize, FileId, World};
use x_sema::stdlib;
use x_syntax::ast::{Item, ItemKind, MemberKind, Pos};
use x_syntax::Diag;

use crate::complete;
use crate::index::{iface_of, index, item_name, member_name, providers, sig_name, Index, Sym};
use crate::mend::mend;
use crate::rpc;
use crate::show::{Shown, View};
use crate::text::{map_line, Src};
use crate::uri;

/// 改动停下来多久以后检查。
const QUIET: Duration = Duration::from_millis(150);

struct Doc {
    /// 编辑器用的地址，原样交回去。
    uri: String,
    text: String,
    version: i64,
}

/// 一起分析的单位。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Root {
    /// 包的根目录。
    Pack(PathBuf),
    /// 不在包里的单个文件。
    File(PathBuf),
    /// 标准库。
    Std,
}

#[derive(Default)]
struct State {
    docs: HashMap<PathBuf, Doc>,
    /// 每个文件最近一次语法上读得懂的内容；写到一半、括号不配对时用它分析。
    good: HashMap<PathBuf, String>,
    strict: HashMap<Root, Rc<Vec<(PathBuf, Diag)>>>,
    lenient: HashMap<Root, Rc<View>>,
    /// 上一次给出过诊断的文件，按单位分开；没有诊断了要发一份空的。
    shown: HashMap<Root, HashSet<PathBuf>>,
    /// 标准库源码写出来的目录，供跳转后打开。
    std_dir: Option<PathBuf>,
}

pub fn run() -> u8 {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let mut r = std::io::stdin().lock();
        loop {
            match rpc::read(&mut r) {
                Ok(Some(v)) => {
                    if tx.send(v).is_err() {
                        return;
                    }
                }
                Ok(None) => return,
                Err(e) => {
                    eprintln!("x lsp: {e}");
                    return;
                }
            }
        }
    });
    let mut st = State::default();
    let mut due: Option<Instant> = None;
    let mut stopping = false;
    loop {
        let msg = match due {
            None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
            Some(t) => rx.recv_timeout(t.saturating_duration_since(Instant::now())),
        };
        let msg = match msg {
            Ok(m) => m,
            Err(RecvTimeoutError::Timeout) => {
                due = None;
                st.publish();
                continue;
            }
            Err(RecvTimeoutError::Disconnected) => return u8::from(!stopping),
        };
        let method = msg["method"].as_str().unwrap_or("");
        let id = &msg["id"];
        let p = &msg["params"];
        if id.is_null() {
            match method {
                "exit" => return u8::from(!stopping),
                _ => {
                    if st.notified(method, p) {
                        due = Some(Instant::now() + QUIET);
                    }
                }
            }
            continue;
        }
        match method {
            // 对服务器发出的请求的答复；没有发过，忽略。
            "" => {}
            "shutdown" => {
                stopping = true;
                rpc::reply(id, Value::Null);
            }
            _ if stopping => rpc::fail(id, -32600, "shutdown was already received"),
            _ => match st.request(method, p) {
                Some(v) => rpc::reply(id, v),
                None => rpc::fail(id, -32601, &format!("{method} is not supported")),
            },
        }
    }
}

fn markdown(d: &Shown) -> String {
    let mut s = format!("```x\n{}\n```", d.code);
    if !d.place.is_empty() {
        s.push_str(&format!("\n\n{}", d.place));
    }
    let doc = d.doc.join("\n");
    if !doc.trim().is_empty() {
        s.push_str(&format!("\n\n---\n\n{doc}"));
    }
    s
}

fn range(src: &Src, p: Pos, len: u32) -> Value {
    let (l, a) = src.to_lsp(p.line, p.col);
    let (_, b) = src.to_lsp(p.line, p.col + len);
    json!({ "start": { "line": l, "character": a }, "end": { "line": l, "character": b } })
}

/// 请求里的位置。
fn position(v: &Value) -> (u32, u32) {
    let n = |k: &str| v[k].as_u64().unwrap_or(0).min(u32::MAX as u64 - 1) as u32;
    (n("line"), n("character"))
}

/// 光标处的名字：分析用的是哪份结果、哪个文件，以及那里的索引。
struct At {
    view: Rc<View>,
    f: FileId,
    ix: Index,
    pos: Pos,
}

impl State {
    // ------------------------------------------------------------ 通知

    /// 返回要不要重新检查。
    fn notified(&mut self, method: &str, p: &Value) -> bool {
        let d = &p["textDocument"];
        let doc_uri = d["uri"].as_str().unwrap_or("");
        let version = d["version"].as_i64().unwrap_or(0);
        match method {
            "textDocument/didOpen" => {
                let Some(path) = self.path(doc_uri) else { return false };
                self.set(path, doc_uri, d["text"].as_str().unwrap_or("").to_string(), version);
            }
            "textDocument/didChange" => {
                let Some(path) = self.path(doc_uri) else { return false };
                // 每次收到的都是全文（见 `capabilities`）。
                let Some(t) = p["contentChanges"].as_array().and_then(|c| c.last()).and_then(|c| c["text"].as_str()) else { return false };
                self.set(path, doc_uri, t.to_string(), version);
            }
            "textDocument/didClose" => {
                let Some(path) = self.path(doc_uri) else { return false };
                self.docs.remove(&path);
                self.good.remove(&path);
                self.stale();
            }
            "textDocument/didSave" | "workspace/didChangeWatchedFiles" => self.stale(),
            _ => return false,
        }
        true
    }

    fn stale(&mut self) {
        self.strict.clear();
        self.lenient.clear();
    }

    fn set(&mut self, path: PathBuf, uri: &str, text: String, version: i64) {
        if path.extension().is_some_and(|e| e == "x") {
            if x_syntax::parse_source_as(&text, is_test(&path)).file.is_some() {
                self.good.insert(path.clone(), text.clone());
            } else if !self.good.contains_key(&path) {
                // 一打开就有语法错误：先用抹掉错误的内容。
                self.good.insert(path.clone(), mend(&text, is_test(&path), None));
            }
        }
        self.docs.insert(path, Doc { uri: uri.to_string(), text, version });
        self.stale();
    }

    // ------------------------------------------------------------ 路径

    /// 地址 → 分析时用的路径。写到临时目录的标准库源码换成编译器里的名字。
    fn path(&self, u: &str) -> Option<PathBuf> {
        let p = normalize(&uri::to_path(u)?);
        if let Some(dir) = &self.std_dir {
            if p.parent() == Some(dir) {
                return Some(stdlib::path(p.file_stem()?.to_str()?));
            }
        }
        Some(p)
    }

    fn uri(&self, p: &Path) -> Option<String> {
        if let Some(d) = self.docs.get(p) {
            return Some(d.uri.clone());
        }
        if p.starts_with("<std>") {
            return Some(uri::from_path(&self.std_dir.as_ref()?.join(p.file_name()?)));
        }
        Some(uri::from_path(p))
    }

    fn root(p: &Path) -> Root {
        if p.starts_with("<std>") {
            return Root::Std;
        }
        if p.file_name().is_some_and(|n| n == "x.pack") {
            return Root::Pack(p.parent().map(Path::to_path_buf).unwrap_or_default());
        }
        World::find_pack_root(p).map_or_else(|| Root::File(p.to_path_buf()), Root::Pack)
    }

    // ------------------------------------------------------------ 分析

    /// `lenient`：读不懂的文件换成最近一次读得懂的内容。
    fn overlay(&self, lenient: bool) -> HashMap<PathBuf, String> {
        self.docs
            .iter()
            .map(|(p, d)| {
                let t = if lenient { self.good.get(p).unwrap_or(&d.text) } else { &d.text };
                (p.clone(), t.clone())
            })
            .collect()
    }

    fn load(root: &Root, mut overlay: HashMap<PathBuf, String>) -> Option<View> {
        let path = match root {
            Root::Pack(p) | Root::File(p) => p.clone(),
            Root::Std => {
                // 用一个只有 `use` 的文件把标准库全部读进来。
                let p = std::env::temp_dir().join("x-lsp-std_test.x");
                overlay.insert(normalize(&p), stdlib::SOURCES.iter().map(|(n, _)| format!("use std.{n}\n")).collect());
                p
            }
        };
        let read = |overlay| x_sema::load_program_lenient(&[path.to_str()?], overlay).ok();
        let p = read(overlay)?;
        // 没打开的文件读不懂时，也抹掉写坏的声明再读一遍，不然里面别的声明都查不到。
        let texts = &p.world.overlay;
        let bad = p.world.files.iter().filter(|f| f.ast.is_none() && f.io_error.is_none() && !texts.contains_key(&f.path));
        let fixed: Vec<_> = bad.map(|f| (f.path.clone(), mend(&f.src, f.test, None))).collect();
        if fixed.is_empty() {
            return Some(View::new(p));
        }
        let mut overlay = p.world.overlay;
        overlay.extend(fixed);
        read(overlay).map(View::new)
    }

    fn view(&mut self, root: &Root) -> Option<Rc<View>> {
        if let Some(v) = self.lenient.get(root) {
            return Some(v.clone());
        }
        let v = Rc::new(Self::load(root, self.overlay(true))?);
        self.lenient.insert(root.clone(), v.clone());
        Some(v)
    }

    /// 和 `x check` 一样的诊断。
    fn diags(&mut self, root: &Root) -> Rc<Vec<(PathBuf, Diag)>> {
        if let Some(d) = self.strict.get(root) {
            return d.clone();
        }
        let out = match root {
            Root::Std => Vec::new(),
            Root::Pack(p) | Root::File(p) => match p.to_str().map(|s| x_sema::load_program_overlay(&[s], self.overlay(false))) {
                Some(Ok(prog)) => prog.report.diags.into_iter().map(|d| (d.path, d.diag)).collect(),
                _ => Vec::new(),
            },
        };
        let out = Rc::new(out);
        self.strict.insert(root.clone(), out.clone());
        out
    }

    /// 文件现在的内容。
    fn src(&self, p: &Path) -> Src {
        match self.docs.get(p) {
            Some(d) => Src::new(&d.text),
            None => Src::new(&std::fs::read_to_string(p).unwrap_or_default()),
        }
    }

    /// 光标处的名字。文件里有语法错误、分析用的是旧内容时，把行号对应过去；
    /// 那一行后来改过，就改用抹掉错误的当前内容。
    fn at(&mut self, p: &Value) -> Option<At> {
        let path = self.path(p["textDocument"]["uri"].as_str()?)?;
        let (line, unit) = position(&p["position"]);
        let cur = self.src(&path);
        let mut pos = cur.from_lsp(line, unit);
        let root = Self::root(&path);
        let mut view = self.view(&root)?;
        let mut f = view.p.world.file_id(&path)?;
        match map_line(&cur, &view.src(f), pos.line) {
            Some(l) => pos.line = l,
            None => {
                let mut overlay = self.overlay(true);
                overlay.insert(path.clone(), mend(&self.docs.get(&path)?.text, is_test(&path), None));
                view = Rc::new(Self::load(&root, overlay)?);
                f = view.p.world.file_id(&path)?;
            }
        }
        let ix = index(&view.p, f);
        Some(At { view, f, ix, pos })
    }

    /// 分析结果里的一处 → 编辑器里的位置。
    fn location(&self, v: &View, f: FileId, p: Pos, len: u32) -> Option<Value> {
        let path = &v.p.world.files[f].path;
        let old = v.src(f);
        let r = match self.docs.get(path) {
            Some(d) => {
                let now = Src::new(&d.text);
                range(&now, Pos { line: map_line(&old, &now, p.line)?, col: p.col }, len)
            }
            None => range(&old, p, len),
        };
        Some(json!({ "uri": self.uri(path)?, "range": r }))
    }

    // ------------------------------------------------------------ 诊断

    fn publish(&mut self) {
        let roots: HashSet<Root> = self.docs.keys().map(|p| Self::root(p)).collect();
        let gone: Vec<Root> = self.shown.keys().filter(|r| !roots.contains(r)).cloned().collect();
        for r in gone {
            for p in self.shown.remove(&r).unwrap_or_default() {
                self.send_diags(&p, &[]);
            }
        }
        for r in roots {
            let all = self.diags(&r);
            let mut by: BTreeMap<PathBuf, Vec<&Diag>> = BTreeMap::new();
            for (p, d) in all.iter() {
                by.entry(p.clone()).or_default().push(d);
            }
            // 打开着的文件总要发一份：编辑器据此知道已经检查过了。
            for p in self.docs.keys().filter(|p| Self::root(p) == r) {
                by.entry(p.clone()).or_default();
            }
            for p in self.shown.remove(&r).unwrap_or_default() {
                by.entry(p).or_default();
            }
            for (p, ds) in &by {
                self.send_diags(p, ds);
            }
            self.shown.insert(r, by.into_iter().filter(|(_, d)| !d.is_empty()).map(|(p, _)| p).collect());
        }
    }

    fn send_diags(&self, p: &Path, ds: &[&Diag]) {
        let Some(uri) = self.uri(p) else { return };
        let src = self.src(p);
        let ds: Vec<Value> = ds.iter().map(|d| diag(&src, d)).collect();
        let mut out = json!({ "uri": uri, "diagnostics": ds });
        if let Some(d) = self.docs.get(p) {
            out["version"] = json!(d.version);
        }
        rpc::notify("textDocument/publishDiagnostics", out);
    }

    // ------------------------------------------------------------ 请求

    fn request(&mut self, method: &str, p: &Value) -> Option<Value> {
        let or_null = |v: Option<Value>| v.unwrap_or(Value::Null);
        Some(match method {
            "initialize" => self.initialize(),
            "textDocument/hover" => or_null(self.hover(p)),
            "textDocument/definition" => or_null(self.definition(p)),
            "textDocument/rename" => or_null(self.rename_label(p)),
            "textDocument/implementation" => or_null(self.implementation(p)),
            "textDocument/references" => or_null(self.references(p)),
            "textDocument/documentHighlight" => or_null(self.highlight(p)),
            "textDocument/completion" => or_null(self.completion(p)),
            "textDocument/signatureHelp" => or_null(self.signature(p)),
            "textDocument/documentSymbol" => or_null(self.symbols(p)),
            "textDocument/formatting" => or_null(self.formatting(p)),
            "textDocument/codeAction" => or_null(self.actions(p)),
            _ => return None,
        })
    }

    fn initialize(&mut self) -> Value {
        self.std_dir = write_std();
        json!({
            "capabilities": {
                "positionEncoding": "utf-16",
                "textDocumentSync": { "openClose": true, "change": 1, "save": true },
                "hoverProvider": true,
                "definitionProvider": true,
                "renameProvider": true,
                "implementationProvider": true,
                "referencesProvider": true,
                "documentHighlightProvider": true,
                "completionProvider": { "triggerCharacters": ["."] },
                "signatureHelpProvider": { "triggerCharacters": ["(", ","] },
                "documentSymbolProvider": true,
                "documentFormattingProvider": true,
                "codeActionProvider": { "codeActionKinds": ["quickfix"] }
            },
            "serverInfo": { "name": "x lsp", "version": env!("CARGO_PKG_VERSION") }
        })
    }

    fn hover(&mut self, p: &Value) -> Option<Value> {
        let a = self.at(p)?;
        let o = a.ix.at(a.pos)?;
        let local = match &o.sym {
            Sym::Local(f, q) if *f == a.f => a.ix.local(*q),
            _ => None,
        };
        let d = a.view.describe(&o.sym, local)?;
        let mut r = range(&a.view.src(a.f), o.pos, o.len);
        let line = p["position"]["line"].clone();
        r["start"]["line"] = line.clone();
        r["end"]["line"] = line;
        Some(json!({ "contents": { "kind": "markdown", "value": markdown(&d) }, "range": r }))
    }

    fn definition(&mut self, p: &Value) -> Option<Value> {
        let a = self.at(p)?;
        let (f, pos, len) = a.view.place(&a.ix.at(a.pos)?.sym)?;
        self.location(&a.view, f, pos, len)
    }

    /// 光标在接口上：提供它的各根线。在接口的成员上：那些线里实现它的成员。
    fn implementation(&mut self, p: &Value) -> Option<Value> {
        let a = self.at(p)?;
        let (iface, member) = iface_of(&a.view.p, &a.ix.at(a.pos)?.sym)?;
        let all = providers(&a.view.p, &iface, member);
        Some(all.iter().filter_map(|s| a.view.place(s)).filter_map(|(f, pos, len)| self.location(&a.view, f, pos, len)).collect())
    }

    /// 标签和变量不共用名字。只改该声明指向的用处，不允许和内外层重名。
    fn rename_label(&mut self, p: &Value) -> Option<Value> {
        let name = p["newName"].as_str()?;
        if !x_syntax::parser::is_snake(name) || x_syntax::token::Kw::from_str(name).is_some() {
            return None;
        }
        let a = self.at(p)?;
        let sym = &a.ix.at(a.pos)?.sym;
        let Sym::Local(_, pos) = sym else { return None };
        if a.ix.local(*pos)?.what != "loop label" {
            return None;
        }
        for (outer, inner) in &a.ix.nested_labels {
            if (outer == pos && a.ix.local(*inner)?.name == name) || (inner == pos && a.ix.local(*outer)?.name == name) {
                return None;
            }
        }
        let mut edits = Vec::new();
        for o in a.ix.occs.iter().filter(|o| o.sym == *sym) {
            let loc = self.location(&a.view, a.f, o.pos, o.len)?;
            edits.push(json!({ "range": loc["range"], "newText": name }));
        }
        let uri = p["textDocument"]["uri"].as_str()?;
        Some(json!({ "changes": { (uri): edits } }))
    }

    fn references(&mut self, p: &Value) -> Option<Value> {
        let with_decl = p["context"]["includeDeclaration"].as_bool().unwrap_or(true);
        let a = self.at(p)?;
        let sym = a.ix.at(a.pos)?.sym.clone();
        let w = &a.view.p.world;
        let mut out = Vec::new();
        for f in 0..w.files.len() {
            // 标准库里的用处只在看标准库时列出。
            if w.is_std(w.files[f].module) && !w.is_std(w.files[a.f].module) {
                continue;
            }
            let ix = index(&a.view.p, f);
            for o in ix.occs.iter().filter(|o| o.sym == sym && (with_decl || !o.decl)) {
                out.extend(self.location(&a.view, f, o.pos, o.len));
            }
        }
        Some(Value::Array(out))
    }

    fn highlight(&mut self, p: &Value) -> Option<Value> {
        let a = self.at(p)?;
        let sym = &a.ix.at(a.pos)?.sym;
        let all = a.ix.occs.iter().filter(|o| o.sym == *sym);
        Some(all.filter_map(|o| self.location(&a.view, a.f, o.pos, o.len)).map(|l| json!({ "range": l["range"] })).collect())
    }

    /// 光标处的补全上下文：把正在写的地方补成能分析的样子，再分析一遍。
    fn spot(&mut self, p: &Value) -> Option<(complete::Before, bool, Pos, Src, Option<(View, FileId, Index)>)> {
        let path = self.path(p["textDocument"]["uri"].as_str()?)?;
        let text = self.docs.get(&path)?.text.clone();
        let text = text.strip_prefix('\u{feff}').unwrap_or(&text).to_string();
        let src = Src::new(&text);
        let (line, unit) = position(&p["position"]);
        let pos = src.from_lsp(line, unit);
        let at = src.offset(pos);
        let test = is_test(&path);
        let b = complete::before(&text, at);
        let mut found = None;
        if !b.quiet {
            // 先照原样补；别处也有错误时，抹掉那些声明再试。
            let t = complete::patched(&text, at, test, &b).or_else(|| {
                let m = mend(&text, test, Some(line as usize));
                (m != text).then(|| complete::patched(&m, at, test, &b)).flatten()
            });
            if let Some(t) = t {
                let mut overlay = self.overlay(true);
                overlay.insert(path.clone(), t);
                if let Some(v) = Self::load(&Self::root(&path), overlay) {
                    if let Some(f) = v.p.world.file_id(&path) {
                        let ix = index(&v.p, f);
                        found = Some((v, f, ix));
                    }
                }
            }
        }
        Some((b, test, pos, src, found))
    }

    fn completion(&mut self, p: &Value) -> Option<Value> {
        let (b, test, pos, src, found) = self.spot(p)?;
        let items = match &found {
            Some((v, f, ix)) if ix.spot.is_some() => complete::items(v, *f, ix.spot.as_ref()?, &b),
            _ => complete::fallback(&b, test),
        };
        let start = src.word_start(pos);
        let r = range(&src, Pos { line: pos.line, col: start }, pos.col - start);
        let out: Vec<Value> = items
            .into_iter()
            .map(|i| {
                let mut v = json!({
                    "label": i.label,
                    "kind": i.kind as u8,
                    "sortText": format!("{}{}", i.group, i.label),
                    "textEdit": { "range": r, "newText": i.insert.as_ref().unwrap_or(&i.label) },
                });
                if !i.detail.is_empty() {
                    v["detail"] = json!(i.detail);
                }
                if !i.doc.is_empty() {
                    v["documentation"] = json!({ "kind": "markdown", "value": i.doc });
                }
                if let Some(m) = &i.import {
                    v["additionalTextEdits"] = json!([import(&src, m)]);
                }
                v
            })
            .collect();
        Some(json!({ "isIncomplete": false, "items": out }))
    }

    fn signature(&mut self, p: &Value) -> Option<Value> {
        let (_, _, _, _, found) = self.spot(p)?;
        let (v, _, ix) = found?;
        let call = ix.spot.as_ref()?.calls.last()?;
        let d = v.describe(&call.callee, None)?;
        let ps = d.params.clone().filter(|p| !p.is_empty())?;
        let label = d.code.split_whitespace().collect::<Vec<_>>().join(" ").replace("( ", "(").replace(", )", ")");
        // 写了名字的参数按名字找，没写的按第几个。
        let named = call.at_name.as_ref().and_then(|n| ps.iter().position(|p| p.split(':').next() == Some(n.as_str())));
        let active = named.unwrap_or(call.at).min(ps.len() - 1);
        let params: Vec<Value> = ps.iter().map(|p| json!({ "label": p.split_whitespace().collect::<Vec<_>>().join(" ") })).collect();
        Some(json!({
            "signatures": [{ "label": label, "documentation": { "kind": "markdown", "value": d.doc.join("\n") }, "parameters": params }],
            "activeSignature": 0,
            "activeParameter": active
        }))
    }

    fn symbols(&mut self, p: &Value) -> Option<Value> {
        let path = self.path(p["textDocument"]["uri"].as_str()?)?;
        let text = &self.docs.get(&path)?.text;
        let test = is_test(&path);
        // 正写到一半时沿用上一次读得懂的内容，大纲不会闪没。
        let (text, ast) = match x_syntax::parse_source_as(text, test).file {
            Some(a) => (text, a),
            None => {
                let t = self.good.get(&path)?;
                (t, x_syntax::parse_source_as(t, test).file?)
            }
        };
        let src = Src::new(text);
        Some(ast.items.iter().enumerate().map(|(i, it)| outline(&src, it, ast.items.get(i + 1))).collect())
    }

    fn formatting(&mut self, p: &Value) -> Option<Value> {
        let path = self.path(p["textDocument"]["uri"].as_str()?)?;
        let text = &self.docs.get(&path)?.text;
        if path.extension().is_none_or(|e| e != "x") {
            return None;
        }
        // 有语法错误时整理不了：不改动，错误本身已经在诊断里。
        let new = x_fmt::format(text).ok()?;
        Some(Value::Array(edits(text, &new)))
    }

    /// 诊断带着现成改法的，作为快速修复给出。
    fn actions(&mut self, p: &Value) -> Option<Value> {
        let path = self.path(p["textDocument"]["uri"].as_str()?)?;
        let uri = self.docs.get(&path)?.uri.clone();
        let (a, b) = (position(&p["range"]["start"]).0 + 1, position(&p["range"]["end"]).0 + 1);
        let all = self.diags(&Self::root(&path));
        let src = self.src(&path);
        let mut out = Vec::new();
        for (_, d) in all.iter().filter(|(q, d)| *q == path && (a..=b).contains(&d.line)) {
            let Some(f) = &d.fix else { continue };
            let r = range(&src, Pos { line: f.line, col: f.col }, f.len);
            let title = match (f.len, f.replace.trim()) {
                (_, "") => "remove the extra part".to_string(),
                (0, t) => format!("add `{t}`"),
                (_, t) => format!("change to `{t}`"),
            };
            let changes = HashMap::from([(uri.clone(), json!([{ "range": r, "newText": f.replace }]))]);
            out.push(json!({ "title": title, "kind": "quickfix", "isPreferred": true, "diagnostics": [diag(&src, d)], "edit": { "changes": changes } }));
        }
        Some(Value::Array(out))
    }
}

fn is_test(p: &Path) -> bool {
    p.file_name().and_then(|n| n.to_str()).is_some_and(x_syntax::is_test_file)
}

fn diag(src: &Src, d: &Diag) -> Value {
    let p = Pos { line: d.line, col: d.col };
    let len = src.end_col(p).saturating_sub(d.col);
    let mut msg = d.message.clone();
    if let Some(h) = &d.hint {
        msg.push_str("\nhint: ");
        msg.push_str(h);
    }
    json!({ "range": range(src, p, len), "severity": if d.is_warning() { 2 } else { 1 }, "code": d.code, "source": "x", "message": msg })
}

/// 在文件开头加一行 `use`：接在最后一个 `use` 后面，没有就放在最前面。
fn import(src: &Src, module: &str) -> Value {
    let is_use = |l: u32| {
        let s: String = src.line(l).iter().collect();
        s == "use" || s.starts_with("use ")
    };
    let last = (1..=src.line_count() as u32).filter(|l| is_use(*l)).max();
    let (line, text) = match last {
        Some(l) => (l, format!("use {module}\n")),
        None => (0, format!("use {module}\n\n")),
    };
    json!({ "range": { "start": { "line": line, "character": 0 }, "end": { "line": line, "character": 0 } }, "newText": text })
}

/// 只改有变化的那几行，光标和折叠的位置不会乱。
fn edits(old: &str, new: &str) -> Vec<Value> {
    if old == new {
        return Vec::new();
    }
    let a: Vec<&str> = old.split_inclusive('\n').collect();
    let b: Vec<&str> = new.split_inclusive('\n').collect();
    let head = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let tail = a[head..].iter().rev().zip(b[head..].iter().rev()).take_while(|(x, y)| x == y).count();
    let end = a.len() - tail;
    // 最后一行没有换行时，结尾的位置在那一行的末尾，不在下一行的开头。
    let stop = match a.last() {
        Some(l) if end == a.len() && !l.ends_with('\n') => json!({ "line": end - 1, "character": l.encode_utf16().count() }),
        _ => json!({ "line": end, "character": 0 }),
    };
    vec![json!({ "range": { "start": { "line": head, "character": 0 }, "end": stop }, "newText": b[head..b.len() - tail].concat() })]
}

/// 大纲里的一项。范围到下一项之前，编辑器用它判断光标在哪一项里。
fn outline(src: &Src, it: &Item, next: Option<&Item>) -> Value {
    let end = next.map_or(src.line_count() as u32, |n| {
        let doc = n.doc.as_ref().map_or(n.pos.line, |d| d.pos.line);
        doc.saturating_sub(1).max(it.pos.line)
    });
    let (name, kind) = match &it.kind {
        ItemKind::Strand(_) => (None, 5),
        ItemKind::Interface(_) => (None, 11),
        ItemKind::Record(_) | ItemKind::Distinct(_) | ItemKind::Membrane(_) => (None, 23),
        ItemKind::Choice(_) => (None, 10),
        ItemKind::Fn(d) if d.owner.is_some() => (None, 6),
        ItemKind::Fn(_) | ItemKind::Act(_) => (None, 12),
        ItemKind::Const(_) => (None, 14),
        ItemKind::Test(t) => (Some(if t.desc.is_empty() { "test".to_string() } else { t.desc.clone() }), 12),
    };
    let id = item_name(&it.kind);
    let name = name.or_else(|| id.map(|i| i.name.clone())).unwrap_or_default();
    let one = |name: String, kind: u8, detail: &str, p: Pos, last: u32| {
        let sel = range(src, p, src.end_col(p) - p.col);
        let (el, ec) = src.to_lsp(last.max(p.line), u32::MAX);
        let mut v = json!({ "name": name, "kind": kind, "range": { "start": sel["start"], "end": { "line": el, "character": ec } }, "selectionRange": sel });
        if !detail.is_empty() {
            v["detail"] = json!(detail);
        }
        v
    };
    let mut v = one(name, kind, "", id.map_or(it.pos, |i| i.pos), end);
    let (l, c) = src.to_lsp(it.pos.line, it.pos.col);
    v["range"]["start"] = json!({ "line": l, "character": c });
    let mut kids = Vec::new();
    match &it.kind {
        ItemKind::Strand(s) => {
            for m in &s.members {
                let (kind, detail) = match &m.kind {
                    MemberKind::Need(_) => (8, "need"),
                    MemberKind::Give(_) => (8, "give"),
                    MemberKind::Keep(_) => (8, "keep"),
                    MemberKind::Var(_) => (8, "var"),
                    MemberKind::Const(_) => (14, "const"),
                    MemberKind::Fn(_) => (6, "fn"),
                    MemberKind::Act(_) => (6, "act"),
                    MemberKind::Tool(_) => (6, "tool"),
                    MemberKind::Weave(_) => (9, ""),
                    MemberKind::During(_) => (9, ""),
                    MemberKind::Migrate(_) => (9, ""),
                };
                let (name, p) = match (member_name(&m.kind), &m.kind) {
                    (Some(n), _) => (n.name.clone(), n.pos),
                    (None, MemberKind::During(d)) => (format!("during {}", d.dep.name), m.pos),
                    (None, MemberKind::Migrate(x)) => (format!("migrate {}", x.keep.name), m.pos),
                    _ => ("weave".to_string(), m.pos),
                };
                kids.push(one(name, kind, detail, p, p.line));
            }
        }
        ItemKind::Interface(x) => kids.extend(x.members.iter().map(|m| one(sig_name(&m.sig).name.clone(), 6, "", sig_name(&m.sig).pos, m.pos.line))),
        ItemKind::Record(x) => kids.extend(x.fields.iter().map(|m| one(m.name.name.clone(), 8, "", m.name.pos, m.name.pos.line))),
        ItemKind::Choice(x) => kids.extend(x.variants.iter().map(|m| one(m.name.name.clone(), 22, "", m.name.pos, m.name.pos.line))),
        ItemKind::Membrane(x) => kids.extend(x.fields.iter().map(|m| one(m.name.name.clone(), 8, "", m.name.pos, m.name.pos.line))),
        _ => {}
    }
    if !kids.is_empty() {
        v["children"] = Value::Array(kids);
    }
    v
}

/// 标准库的源码编在编译器里，写一份到临时目录，跳转时才有文件可以打开。目录名带着内容的散列，
/// 换了版本就写到新目录。写不出来时，跳转到标准库没有结果，别的不受影响。
fn write_std() -> Option<PathBuf> {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in stdlib::SOURCES.iter().flat_map(|(n, s)| n.bytes().chain(s.bytes())) {
        h = (h ^ b as u64).wrapping_mul(0x100_0000_01b3);
    }
    let dir = normalize(&std::env::temp_dir().join(format!("x-std-{h:016x}")));
    std::fs::create_dir_all(&dir).ok()?;
    for (n, s) in stdlib::SOURCES {
        let p = dir.join(format!("{n}.x"));
        if std::fs::read_to_string(&p).is_ok_and(|old| old == *s) {
            continue;
        }
        std::fs::write(&p, s).ok()?;
    }
    Some(dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
        let mut all: Vec<_> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).collect();
        all.sort();
        for p in all {
            if p.is_dir() {
                sources(&p, out);
            } else if p.extension().is_some_and(|e| e == "x") {
                out.push(p);
            }
        }
    }

    /// 代码写到一半时什么样子都可能出现：把示例随意弄坏，再在弄坏的地方请求一遍，服务器不能崩溃。
    /// 平时每个文件只试几次；环境变量 `X_LSP_FUZZ` 指定次数。
    #[test]
    fn damaged_code_never_panics() {
        let rounds = std::env::var("X_LSP_FUZZ").ok().and_then(|n| n.parse().ok()).unwrap_or(3);
        let mut files = Vec::new();
        sources(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../spec/examples"), &mut files);
        assert!(!files.is_empty());
        let bits = ["", ".", "(", ")", "{", "}", "[", "\n", ",", ": ", "=", "|", "\"", "@", "self.", "match ", "fn ", " wait ", "/// ", "😀"];
        std::thread::scope(|s| {
            for (k, path) in files.iter().enumerate() {
                s.spawn(move || {
                    let mut seed = 0x9e37_79b9_7f4a_7c15u64 ^ (k as u64 + 1);
                    let mut next = |n: usize| {
                        seed ^= seed << 13;
                        seed ^= seed >> 7;
                        seed ^= seed << 17;
                        (seed % n.max(1) as u64) as usize
                    };
                    let path = normalize(path);
                    let uri = uri::from_path(&path);
                    let good = std::fs::read_to_string(&path).unwrap();
                    let mut st = State::default();
                    st.set(path.clone(), &uri, good.clone(), 0);
                    let cs: Vec<char> = good.chars().collect();
                    for r in 0..rounds {
                        let a = next(cs.len());
                        let b = (a + [0, 0, 1, 5, 40, 400][next(6)]).min(cs.len());
                        let head: String = cs[..a].iter().collect::<String>() + bits[next(bits.len())];
                        let tail: String = if next(4) == 0 { String::new() } else { cs[b..].iter().collect() };
                        let src = Src::new(&head);
                        let (line, character) = src.to_lsp(src.line_count() as u32, u32::MAX);
                        let at = json!({
                            "textDocument": { "uri": uri },
                            "position": { "line": line, "character": character },
                            "range": { "start": { "line": 0, "character": 0 }, "end": { "line": line, "character": 0 } },
                            "context": { "includeDeclaration": true }
                        });
                        st.set(path.clone(), &uri, head.clone() + &tail, r as i64);
                        let what = format!("{}，第 {r} 次，偏移 {a}..{b}", path.display());
                        let ok = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                            for m in ["hover", "definition", "implementation", "references", "documentHighlight", "completion", "signatureHelp", "documentSymbol", "formatting", "codeAction"] {
                                st.request(&format!("textDocument/{m}"), &at);
                            }
                        }));
                        assert!(ok.is_ok(), "{what}");
                    }
                });
            }
        });
    }

    /// 临时的包；用完删掉。
    struct Pack(PathBuf);

    impl Pack {
        fn new(name: &str, files: &[(&str, &str)]) -> Pack {
            let dir = normalize(&std::env::temp_dir().join(format!("x_lsp_{name}_{}", std::process::id())));
            for (f, text) in [("x.pack", "pack demo @1.0.0\n")].iter().chain(files) {
                let p = dir.join(f);
                std::fs::create_dir_all(p.parent().unwrap()).unwrap();
                std::fs::write(p, text).unwrap();
            }
            Pack(dir)
        }

        /// 在 `file` 里第一处 `text` 的开头问一次，把回答里的每一处写成 `文件:行 那一行`。
        fn ask(&self, st: &mut State, method: &str, file: &str, text: &str) -> Vec<String> {
            let path = self.0.join(file);
            let all = std::fs::read_to_string(&path).unwrap();
            let at = all.find(text).unwrap_or_else(|| panic!("{file} 里没有 {text}"));
            let head = &all[..at];
            let line = head.matches('\n').count();
            let character = head[head.rfind('\n').map_or(0, |i| i + 1)..].encode_utf16().count();
            let q = json!({ "textDocument": { "uri": uri::from_path(&path) }, "position": { "line": line, "character": character } });
            let got = st.request(&format!("textDocument/{method}"), &q).unwrap();
            let one = |l: &Value| {
                let p = uri::to_path(l["uri"].as_str().unwrap()).unwrap();
                let line = l["range"]["start"]["line"].as_u64().unwrap() as usize;
                let name = p.file_name().unwrap().to_string_lossy().into_owned();
                format!("{name}:{} {}", line + 1, std::fs::read_to_string(p).unwrap().lines().nth(line).unwrap().trim())
            };
            match &got {
                Value::Null => vec!["null".into()],
                Value::Array(ls) => ls.iter().map(one).collect(),
                l => vec![one(l)],
            }
        }
    }

    impl Drop for Pack {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    const IFACE: &str = "/// 书架。\npub interface Shelf @1 {\n    /// 有几本。\n    fn count() -> I64\n\n    /// 放一本。\n    act put(name: String)\n}\n\nrecord Book {\n    name: String\n}\n";
    const WOOD: &str = "use demo.api\n\n/// 木头的。\nstrand Wood @1 {\n    /// 书架。\n    give shelf: api.Shelf@1\n    var n: I64 = 0\n\n    weave {\n        provide shelf = self\n    }\n\n    fn count() -> I64 {\n        return n\n    }\n\n    act put(name: String) {\n        forward {\n            set n = n + name.len()\n        }\n        backward {\n            set n = n - name.len()\n        }\n    }\n}\n";
    const USER: &str = "use demo.api\n\n/// 用书架的。\nstrand Reader @1 {\n    need books: api.Shelf@1\n\n    /// 有几本。\n    tool total() -> I64 {\n        return books.count()\n    }\n}\n\n/// 假的。\nstrand Fake @1 {\n    /// 书架。\n    give one: api.Shelf@1\n\n    weave {\n        provide one = self\n    }\n\n    /// 有几本。\n    tool count() -> I64 {\n        return 7\n    }\n}\n";

    #[test]
    fn implementation_lists_the_strands_that_provide_an_interface() {
        let pack = Pack::new("impl", &[("api/api.x", IFACE), ("wood/wood.x", WOOD), ("use/use.x", USER)]);
        let mut st = State::default();
        let strands = ["use.x:14 strand Fake @1 {", "wood.x:4 strand Wood @1 {"];
        for (file, text) in [("api/api.x", "Shelf @1"), ("use/use.x", "Shelf@1"), ("use/use.x", "books:"), ("use/use.x", "books.count"), ("wood/wood.x", "shelf:"), ("wood/wood.x", "shelf = self")] {
            let mut got = pack.ask(&mut st, "implementation", file, text);
            got.sort();
            assert_eq!(got, strands, "{file} {text}");
        }
        for (file, text) in [("api/api.x", "count()"), ("use/use.x", "count()\n")] {
            let mut got = pack.ask(&mut st, "implementation", file, text);
            got.sort();
            assert_eq!(got, ["use.x:23 tool count() -> I64 {", "wood.x:13 fn count() -> I64 {"], "{file} {text}");
        }
        // `Fake` 没有写 `put`：只列出写了的。
        assert_eq!(pack.ask(&mut st, "implementation", "api/api.x", "put("), ["wood.x:17 act put(name: String) {"]);
        // 不是接口的名字没有实现。
        assert_eq!(pack.ask(&mut st, "implementation", "api/api.x", "Book"), ["null"]);
        assert_eq!(pack.ask(&mut st, "implementation", "wood/wood.x", "n: I64"), ["null"]);
    }

    #[test]
    fn record_defaults_and_update() {
        let src = "record R {\n    a: I64 = 7\n    z: String\n}\nfn f(old: R, other: String) -> R {\n    return R { z: other, ..old }\n}\n";
        let pack = Pack::new("defaults", &[("v/v.x", src)]);
        let mut st = State::default();
        let path = normalize(&pack.0.join("v/v.x"));
        let uri = uri::from_path(&path);
        let q = |line: usize, character: usize| json!({ "textDocument": { "uri": uri }, "position": { "line": line, "character": character } });
        st.set(path.clone(), &uri, src.to_string(), 0);
        let hover = st.request("textDocument/hover", &q(1, 4)).unwrap().to_string();
        assert!(hover.contains("a: I64 = 7"), "{hover}");
        st.set(path.clone(), &uri, src.replace("..old", ".."), 1);
        let got = st.request("textDocument/completion", &q(5, "    return R { z: other, ..".len())).unwrap();
        let items = got["items"].as_array().unwrap();
        assert_eq!(items.iter().map(|i| &i["label"]).collect::<Vec<_>>(), ["old"], "{got}");
        st.set(path, &uri, src.replace("z: other, ..old", ""), 2);
        let got = st.request("textDocument/completion", &q(5, "    return R { ".len())).unwrap();
        let items = got["items"].as_array().unwrap();
        let field = |n| items.iter().find(|i| i["label"] == n).unwrap();
        assert_eq!(field("a")["detail"], "a: I64 = 7");
        assert!(field("z")["sortText"].as_str().unwrap() < field("a")["sortText"].as_str().unwrap());
    }

    #[test]
    fn loop_labels_and_pairs() {
        let src = "fn visit(xs: List[String]) {\n    outer: for outer, x in xs {\n        inner: while true {\n            if outer == 0 {\n                break inner\n            }\n            continue outer\n        }\n    }\n}\n";
        let pack = Pack::new("labels", &[("v/v.x", src)]);
        let mut st = State::default();
        assert_eq!(pack.ask(&mut st, "definition", "v/v.x", "outer\n"), ["v.x:2 outer: for outer, x in xs {"]);
        let path = normalize(&pack.0.join("v/v.x"));
        let uri = uri::from_path(&path);
        let q = |line: usize, character: usize| json!({ "textDocument": { "uri": uri }, "position": { "line": line, "character": character } });
        st.set(path.clone(), &uri, src.to_string(), 0);
        for (name, ty) in [("outer,", "I64"), ("x in", "String")] {
            let at = src.lines().nth(1).unwrap().find(name).unwrap();
            let shown = st.request("textDocument/hover", &q(1, at)).unwrap().to_string();
            assert!(shown.contains(ty), "{shown}");
        }
        let mut rename = q(6, 21);
        rename["newName"] = json!("rows");
        let edits = st.request("textDocument/rename", &rename).unwrap();
        assert_eq!(edits["changes"][&uri].as_array().unwrap().len(), 2, "{edits}");
        rename["newName"] = json!("inner");
        assert!(st.request("textDocument/rename", &rename).unwrap().is_null());
        st.set(path, &uri, src.replace("break inner", "break "), 1);
        let all = st.request("textDocument/completion", &q(4, 22)).unwrap().to_string();
        assert!(all.contains("\"inner\"") && all.contains("\"outer\""), "{all}");
    }

    /// `many` 的依赖：循环变量就是其中一根线的句柄，`.` 后面列得出接口的成员，也能转到实现。
    #[test]
    fn loops_over_many_strands_know_the_interface() {
        let user = USER.replace("api.Shelf@1\n\n    /// 有几本。", "api.Shelf@1 many\n\n    /// 有几本。").replace("        return books.count()", "        var sum = 0\n        for b in books {\n            set sum = sum + b.count()\n        }\n        return sum");
        let pack = Pack::new("many", &[("api/api.x", IFACE), ("wood/wood.x", WOOD), ("use/use.x", &user)]);
        let mut st = State::default();
        let mut got = pack.ask(&mut st, "implementation", "use/use.x", "count()\n        }");
        got.sort();
        assert_eq!(got, ["use.x:27 tool count() -> I64 {", "wood.x:13 fn count() -> I64 {"]);
        let path = normalize(&pack.0.join("use/use.x"));
        let line = user.lines().position(|l| l.contains("b.count()")).unwrap();
        let character = user.lines().nth(line).unwrap().find("b.count").unwrap() + 2;
        let q = json!({ "textDocument": { "uri": uri::from_path(&path) }, "position": { "line": line, "character": character } });
        st.set(path.clone(), &uri::from_path(&path), user.clone(), 0);
        let all = st.request("textDocument/completion", &q).unwrap().to_string();
        assert!(all.contains("\"count\"") && all.contains("\"put\""), "{all}");
    }

    /// 几种错误并列（types.md 6.4）：同名的分支跳到写出的那个类型，补全带上类型，`OverBudget` 也列得出。
    #[test]
    fn errors_side_by_side() {
        let code = "use std.net\n\nchoice Low {\n    timeout\n    small(n: I64)\n}\n\nchoice High {\n    small(why: String)\n}\n\nfn f(r: Result[I64, Low | High | net.NetErr | OverBudget]) -> I64 {\n    return match r {\n        ok(n) => n\n        err(High.small(_)) => 1\n        err(Low.small(_)) => 2\n        err(OverBudget) => 3\n        err(_) => 4\n    }\n}\n";
        let pack = Pack::new("errors", &[("e/e.x", code)]);
        let mut st = State::default();
        assert_eq!(pack.ask(&mut st, "definition", "e/e.x", "small(_)) => 1"), ["e.x:9 small(why: String)"]);
        assert_eq!(pack.ask(&mut st, "definition", "e/e.x", "small(_)) => 2"), ["e.x:5 small(n: I64)"]);
        let path = normalize(&pack.0.join("e/e.x"));
        let mut labels = |old: &str, new: &str| -> Vec<String> {
            let text = code.replace(old, new);
            let line = text.lines().position(|l| l.contains(new)).unwrap();
            let character = text.lines().nth(line).unwrap().find(new).unwrap() + new.find(')').unwrap();
            let q = json!({ "textDocument": { "uri": uri::from_path(&path) }, "position": { "line": line, "character": character } });
            st.set(path.clone(), &uri::from_path(&path), text, 0);
            let got = st.request("textDocument/completion", &q).unwrap();
            let list = got["items"].as_array().or(got.as_array()).unwrap().clone();
            list.iter().map(|i| i["label"].as_str().unwrap().to_string()).collect()
        };
        let all = labels("err(_) => 4", "err() => 4");
        for want in ["Low.timeout", "net.NetErr.timeout", "Low.small", "High.small", "closed", "OverBudget", "_"] {
            assert_eq!(all.iter().filter(|l| *l == want).count(), 1, "{want}: {all:?}");
        }
        assert!(!all.iter().any(|l| l == "timeout" || l == "small"), "{all:?}");
        let one = labels("err(_) => 4", "err(High.) => 4");
        assert!(one.iter().any(|l| l == "small") && !one.iter().any(|l| l.contains("timeout") || l == "OverBudget"), "{one:?}");
    }

    #[test]
    fn interfaces_with_the_same_name_are_kept_apart() {
        let other = "use std.net\n\n/// 另一种书架。\npub interface Shelf @1 {\n    /// 有几本。\n    fn count() -> I64\n}\n\n/// 铁的。\nstrand Iron @1 {\n    /// 书架。\n    give a: Shelf@1\n    /// 书架。\n    give b: Shelf@1\n\n    /// 有几本。\n    tool count() -> I64 {\n        return 1\n    }\n}\n\n/// 假的网络。\nstrand Net @1 {\n    /// 网络。\n    give http: net.Http@1\n}\n";
        let pack = Pack::new("same", &[("api/api.x", IFACE), ("wood/wood.x", WOOD), ("other/other.x", other)]);
        let mut st = State::default();
        // 一根线用两个键提供，只列一次。
        assert_eq!(pack.ask(&mut st, "implementation", "other/other.x", "Shelf @1"), ["other.x:10 strand Iron @1 {"]);
        assert_eq!(pack.ask(&mut st, "implementation", "other/other.x", "count() -> I64\n"), ["other.x:17 tool count() -> I64 {"]);
        assert_eq!(pack.ask(&mut st, "implementation", "api/api.x", "Shelf @1"), ["wood.x:4 strand Wood @1 {"]);
        // 标准库的接口，提供它的线在自己的包里。
        assert_eq!(pack.ask(&mut st, "implementation", "other/other.x", "Http@1"), ["other.x:23 strand Net @1 {"]);
    }

    #[test]
    fn broken_files_on_disk_keep_their_good_declarations() {
        let broken = IFACE.replace("    name: String\n}", "    name: String(\n}");
        assert!(x_syntax::parse_source_as(&broken, false).file.is_none());
        let pack = Pack::new("broken", &[("api/api.x", &broken), ("wood/wood.x", WOOD), ("use/use.x", USER)]);
        let mut st = State::default();
        assert_eq!(pack.ask(&mut st, "definition", "wood/wood.x", "Shelf@1"), ["api.x:2 pub interface Shelf @1 {"]);
        assert_eq!(pack.ask(&mut st, "definition", "use/use.x", "count()\n"), ["api.x:4 fn count() -> I64"]);
        assert_eq!(pack.ask(&mut st, "implementation", "use/use.x", "Shelf@1").len(), 2);
        // 文件里写坏的是别的声明，在这个文件里也能查。
        assert_eq!(pack.ask(&mut st, "implementation", "api/api.x", "Shelf @1").len(), 2);
        // 诊断还是照原来的内容给。
        let ds = st.diags(&Root::Pack(pack.0.clone()));
        assert!(ds.iter().any(|(p, _)| p.ends_with("api.x")), "{ds:?}");
    }

    #[test]
    fn formatting_touches_only_changed_lines() {
        let e = edits("a\nb \nc\n", "a\nb\nc\n");
        assert_eq!(e[0]["range"], json!({ "start": { "line": 1, "character": 0 }, "end": { "line": 2, "character": 0 } }));
        assert_eq!(e[0]["newText"], "b\n");
        assert!(edits("a\n", "a\n").is_empty());
        let e = edits("a\nb", "a\nb\n");
        assert_eq!(e[0]["range"]["end"], json!({ "line": 1, "character": 1 }));
    }
}
