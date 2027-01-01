//! Host-only origins, document generations and single in-flight requests.
//! A provider cannot turn a page-supplied JSON document into a Source.
use super::*;
use serde::{Deserialize, Serialize};
pub(super) const OPS: [&str; 6] = [
    "web.open",
    "web.next",
    "web.pick",
    "web.cancel",
    "web.deliver",
    "web.close",
];
const MAX: i64 = 9_007_199_254_740_991;
static ID: AtomicI64 = AtomicI64::new(1);

/// One trusted application. The host supplies immutable UTF-8 resources, never a directory.
pub struct Browser {
    pub provider: PathBuf,
    pub hidden: bool,
    pub allow_pick: bool,
    pub entry: String,
    pub assets: BTreeMap<String, String>,
}
impl Browser {
    pub(super) fn init(&self) -> Value {
        json!({"op":"web","entry":self.entry,"assets":self.assets,"hidden":self.hidden,"pick":self.allow_pick,
 "bridge":include_str!("../../../../../../../desktop/bridge.js")})
    }
}
impl Runtime {
    pub fn allow_browser(
        &self,
        strand: &str,
        key: &str,
        b: Browser,
        wait: Duration,
    ) -> Result<(), String> {
        if b.hidden && b.allow_pick
            || !b.entry.ends_with(".html")
            || !b.assets.contains_key(&b.entry)
            || b.assets.len() > 64
            || b.assets.keys().any(|s| {
                s.len() > 128
                    || s.starts_with('.')
                    || !s
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
                    || !(s == &b.entry || s.ends_with(".js") || s.ends_with(".css"))
            })
            || b.assets.values().map(String::len).sum::<usize>() > 786432
            || serde_json::to_vec(&b.init()).map_or(true, |s| s.len() > 1048576)
        {
            return Err("invalid local page list or selection permission".into());
        }
        let policy = Desktop {
            provider: b.provider.clone(),
            hidden: b.hidden,
            clipboard: false,
            dialogs: false,
            tray: false,
            notification: None,
        };
        self.desktop_site(strand, key, policy, Some(b), wait)
    }
}
#[derive(Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Doc {
    id: i64,
    generation: i64,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Packet {
    version: i64,
    document: Doc,
    number: i64,
    action: String,
    payload: String,
    cancel: bool,
}
impl Doc {
    fn read(i: &mut Input<'_>) -> ResultIo<Self> {
        let mut d = section(i)?;
        Ok(Self {
            id: int(&mut d)?,
            generation: int(&mut d)?,
        })
    }
    fn write(self, o: &mut Output) {
        o.record(|o| {
            o.i64(self.id as u64).i64(self.generation as u64);
        })
    }
    fn source(self, o: &mut Output, b: &Browser, gesture: bool) {
        o.record(|o| {
            self.write(o);
            system::choice(o, 0);
            o.0.extend([1, 1, gesture.into(), b.allow_pick.into()]);
        });
    }
}
enum Work {
    Idle,
    Submit(String),
    Pick,
    Waiting,
    Selected(Option<String>),
    Cancel,
    Closing,
}
struct Page {
    doc: Doc,
    last: i64,
    work: Work,
}
impl Page {
    fn new(doc: Doc) -> Self {
        Self {
            doc,
            last: 0,
            work: Work::Idle,
        }
    }
    fn accept(&mut self, b: &Browser, m: &Packet, gesture: bool) -> bool {
        if m.document != self.doc || m.version != 1 || !(1..=MAX).contains(&m.number) {
            return false;
        }
        if m.cancel {
            if m.action != "cancel"
                || !m.payload.is_empty()
                || self.last != m.number
                || matches!(self.work, Work::Closing | Work::Cancel | Work::Idle)
            {
                return false;
            }
            self.work = Work::Cancel;
            return true;
        }
        if !matches!(self.work, Work::Idle) || m.number <= self.last {
            return false;
        }
        self.work = match m.action.as_str() {
            "submit" if m.payload.len() <= 65536 && !m.payload.trim().is_empty() => {
                Work::Submit(m.payload.clone())
            }
            "pick" if b.allow_pick && gesture && m.payload.is_empty() => Work::Pick,
            _ => return false,
        };
        self.last = m.number;
        true
    }
}
#[derive(Default)]
pub(super) struct Pages(BTreeMap<i64, Page>);
impl Pages {
    pub(super) fn event(&mut self, b: &Browser, v: &Value) -> ResultIo<Option<Vec<u8>>> {
        let d: Doc = serde_json::from_value(v["document"].clone()).map_err(|_| bad())?;
        let Some(p) = self.0.get_mut(&d.id).filter(|p| p.doc == d) else {
            return Ok(None);
        };
        let mut out = Output(vec![0, 1]);
        match v["kind"].as_str() {
            Some("detached") => {
                self.0.remove(&d.id);
                out.u32(2).record(|o| d.write(o));
            }
            _ if matches!(p.work, Work::Closing) => return Ok(None),
            Some("refreshed") if d.generation < MAX => {
                let new = Doc {
                    id: d.id,
                    generation: d.generation + 1,
                };
                *p = Page::new(new);
                out.u32(3).record(|o| {
                    d.write(o);
                    new.source(o, b, false);
                });
            }
            Some("incoming") => {
                let Some(raw) = v["raw"].as_str().filter(|s| s.len() <= 524288) else {
                    return Ok(None);
                };
                let Ok(m) = serde_json::from_str::<Packet>(raw) else {
                    return Ok(None);
                };
                let gesture = v["gesture"] == true;
                if !p.accept(b, &m, gesture) {
                    return Ok(None);
                }
                out.u32(0).record(|o| {
                    d.source(o, b, gesture);
                    o.record(|o| {
                        o.i64(1);
                        d.write(o);
                        o.i64(m.number as u64).string(&m.action).string(&m.payload);
                        o.0.push(m.cancel.into());
                    });
                });
            }
            Some("selected") if matches!(p.work, Work::Waiting) && v["number"] == p.last => {
                let token = match &v["token"] {
                    Value::Null => None,
                    Value::String(s)
                        if (32..=256).contains(&s.len())
                            && s.bytes().all(|c| c.is_ascii_hexdigit()) =>
                    {
                        Some(s.clone())
                    }
                    _ => return Err(bad()),
                };
                out.u32(1).record(|o| {
                    d.source(o, b, false);
                    o.i64(p.last as u64).option(&token, |o, t| {
                        o.record(|o| {
                            d.write(o);
                            o.i64(p.last as u64).string(t);
                        })
                    });
                });
                p.work = Work::Selected(token);
            }
            _ => return Ok(None),
        }
        Ok(Some(out.0))
    }
}
impl Session {
    pub(super) fn web(
        &mut self,
        b: &Browser,
        member: usize,
        i: &mut Input<'_>,
    ) -> ResultIo<Vec<u8>> {
        let mut out = Output(vec![0]);
        if member == 0 {
            let title = text(i, 1024)?;
            if self.pages.0.len() >= 16 || text(i, 128)? != b.entry {
                return Err(denied());
            }
            let id = ID.fetch_add(1, Ordering::Relaxed);
            if !(1..=MAX).contains(&id) {
                return Err(bad());
            }
            let d = Doc { id, generation: 1 };
            if self.send(json!({"op":"open","document":d,"title":title}))? != true {
                return Err(closed());
            }
            self.pages.0.insert(id, Page::new(d));
            d.source(&mut out, b, false);
            return Ok(out.0);
        }
        let mut reply;
        let i = if member == 4 {
            reply = section(i)?;
            &mut reply
        } else {
            i
        };
        let d = Doc::read(i)?;
        let p = self
            .pages
            .0
            .get(&d.id)
            .filter(|p| p.doc == d)
            .ok_or_else(closed)?;
        let number = if member == 5 { 0 } else { int(i)? };
        if member != 5 && number != p.last {
            return Err(denied());
        }
        let (req, next) = match (member, &p.work) {
            (2, Work::Pick) if b.allow_pick => (
                json!({"op":"pick","document":d,"number":number}),
                Work::Waiting,
            ),
            (
                3,
                Work::Cancel | Work::Waiting | Work::Pick | Work::Selected(_) | Work::Submit(_),
            ) => (
                json!({"op":"cancel","document":d,"number":number}),
                Work::Idle,
            ),
            (4, work) => {
                let value = i.string().filter(|s| s.len() <= 65536).ok_or_else(bad)?;
                let file = if byte(i)? == 0 {
                    None
                } else {
                    let mut f = section(i)?;
                    if Doc::read(&mut f)? != d || int(&mut f)? != number {
                        return Err(denied());
                    }
                    Some(text(&mut f, 256)?)
                };
                match work {
                    Work::Submit(body) if body == &value && file.is_none() => {}
                    Work::Selected(t) if t == &file => {}
                    _ => return Err(denied()),
                }
                let file = file.map(|token| json!({"document":d,"number":number,"token":token}));
                (
                    json!({"op":"deliver","document":d,"number":number,"text":value,"file":file}),
                    Work::Idle,
                )
            }
            (5, Work::Closing) => return Ok(out.0),
            (5, _) => (json!({"op":"close","document":d}), Work::Closing),
            _ => return Err(denied()),
        };
        if self.send(req)? != true {
            return Err(closed());
        }
        self.pages.0.get_mut(&d.id).unwrap().work = next;
        Ok(out.0)
    }
}
