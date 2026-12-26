//! One isolated application document and its dedicated xhost control pipe.
//! Only the trusted UI owner may bind a source, choose routes or deliver replies.
//! Never use an application pipe for settings, approval, or other host tools.
use crate::schema;
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
};

const MAX: usize = 1 << 20;
const JS_MAX: u64 = (1 << 53) - 1;

/// Capture this token in the originating document's event handler. Never take
/// identity from a page message or look up the current token for an old event.
#[derive(Clone)]
pub struct Document(Arc<()>);

#[derive(Default)]
pub struct Preview {
    active: Option<Document>,
    routes: BTreeMap<String, (String, String)>,
    last: u64,
    pending: BTreeMap<u64, u64>,
}

fn parse(raw: &str) -> Option<Value> {
    if raw.len() > MAX {
        return None;
    }
    schema::parse(raw).ok()
}

impl Preview {
    /// Invalidate all pending work, including on failed replacement. Bind only
    /// names approved for this immutable image. Ambiguous aliases are rejected.
    pub fn open(&mut self, routes: &[(&str, &str, &str)]) -> Option<Document> {
        self.close();
        if routes.len() > 1024 {
            return None;
        }
        let mut table = BTreeMap::new();
        for &(name, strand, tool) in routes {
            if [name, strand, tool]
                .iter()
                .any(|s| s.trim().is_empty() || s.len() > 1024)
                || table
                    .insert(name.to_owned(), (strand.to_owned(), tool.to_owned()))
                    .is_some()
            {
                return None;
            }
        }
        let doc = Document(Arc::new(()));
        self.active = Some(doc.clone());
        self.routes = table;
        Some(doc)
    }
    pub fn close(&mut self) {
        self.active = None;
        self.routes.clear();
        self.pending.clear();
        self.last = 0;
    }
    fn current(&self, source: &Document) -> bool {
        self.active
            .as_ref()
            .is_some_and(|d| Arc::ptr_eq(&d.0, &source.0))
    }
    /// Accept only {id,name,args}. Only the returned packet goes to the private
    /// application host. A broken transport must invalidate the document.
    pub fn request(&mut self, source: &Document, raw: &str) -> Option<String> {
        if !self.current(source) || self.pending.len() >= 24 {
            return None;
        }
        let Value::Object(mut msg) = parse(raw)? else {
            return None;
        };
        if msg.len() != 3 {
            return None;
        }
        let id = msg.get("id")?.as_u64()?;
        if id <= self.last || id > JS_MAX {
            return None;
        }
        let (strand, tool) = self.routes.get(msg.get("name")?.as_str()?)?;
        let args = msg.remove("args")?;
        if !args.is_object() {
            return None;
        }
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let ticket = NEXT
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
            .ok()?;
        let packet = json!({
            "id": ticket, "op": "call", "strand": strand,
            "tool": tool, "args": args, "limit_ms": 30000
        })
        .to_string();
        if packet.len() > MAX {
            return None;
        }
        self.last = id;
        self.pending.insert(ticket, id);
        Some(packet)
    }
    /// Run at delivery on the UI owner, after authenticating the sending pipe.
    /// Forward only ordinary values. Control diagnostics and drafts stay private.
    pub fn reply(&mut self, source: &Document, raw: &str) -> Option<Value> {
        if !self.current(source) {
            return None;
        }
        let Some(Value::Object(mut msg)) = parse(raw) else {
            // A broken reply cannot safely be correlated. Retire all tickets.
            self.close();
            return None;
        };
        let ticket = msg.get("id")?.as_u64()?;
        let id = self.pending.remove(&ticket)?;
        if msg.len() == 2 {
            if let Some(value) = msg.remove("ok") {
                return Some(json!({"id":id,"ok":value}));
            }
        }
        Some(json!({"id":id,"error":"应用调用未完成"}))
    }
}
