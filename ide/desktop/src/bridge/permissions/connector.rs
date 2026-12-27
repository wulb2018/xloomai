//! Local MCP approval. Inspection and execution are distinct user decisions.
mod local;
use super::{
    json, post, why, Action, Book, Host, Kind, Pending, Result, Session, Subject, Value, STALE,
    STRAND, WAIT,
};
use local::{Failure, Plan};
use std::{
    fs::File,
    sync::Arc,
    thread::{self, JoinHandle},
    time::{Instant, SystemTime, UNIX_EPOCH},
};

const KIND: Kind = Kind::Connector;
struct Grant {
    book: Arc<Book>,
    host: Host,
    serial: i64,
    proof: Value,
}
impl Grant {
    fn withdraw(&mut self) -> Result<()> {
        let provider = self.book.withdraw(self.serial);
        let local = self
            .host
            .query(STRAND, "withdraw", json!({"serial":self.serial}))?;
        if local != true {
            return Err(STALE.into());
        }
        self.host.save_history()?;
        provider.map_err(why)
    }
}

pub(super) struct Job {
    worker: JoinHandle<std::result::Result<String, Failure>>,
    grant: Option<Grant>,
    identity: Value,
    details: Value,
    _settings: File,
}

fn subject<'a>(plan: &'a Plan, purpose: &'a str) -> Subject<'a> {
    Subject {
        principal: KIND.principal(),
        publisher: &plan.publisher,
        app: &plan.project,
        version: &plan.source,
        purpose,
        policy_version: 1,
        generation: 1,
        verified: true,
        sensitive: false,
        delegated: false,
        preview: false,
    }
}
fn purpose(plan: &Plan, declaration: &str) -> Result<String> {
    if declaration.len() != 64 || !declaration.bytes().all(|c| c.is_ascii_hexdigit()) {
        return Err(STALE.into());
    }
    Ok(format!("{}{declaration}", plan.purpose))
}

impl Session {
    fn connector_offer(&mut self, raw: &str, shown: Value) -> Result<Value> {
        self.history.ticket = super::new_ticket()?;
        let token = self.history.ticket.clone();
        self.history.pending = Some(Pending {
            kind: KIND,
            tree: None,
            token: token.clone(),
            plan: raw.to_owned(),
            shown: shown.clone(),
            created: Instant::now(),
        });
        Ok(json!({"ticket":token,"connector":true,"page":shown}))
    }

    pub(super) fn connector(
        &mut self,
        mut identity: Value,
        raw: &str,
        address: &str,
        settings: File,
        approved: Option<Pending>,
    ) -> Result<Option<Value>> {
        let plan = Plan::read(&self.root, raw, address)?;
        identity["expected"] = json!(raw);
        let details = plan.details.clone();
        let mut host = self.permission_host(KIND)?;
        let last = host.query(STRAND, "browse", json!({"index":-1}))?;
        let total = last["ok"]["total"]
            .as_i64()
            .filter(|n| (0..=128).contains(n))
            .ok_or(STALE)?;
        let book = self.scoped_book(KIND, total == 0 && approved.is_none())?;
        let (serial, proof, purpose) = if let Some(pending) = approved {
            if pending.plan != raw || pending.shown["details"] != details {
                return Err(STALE.into());
            }
            if pending.shown["stage"] == "inspect" {
                let worker = thread::Builder::new()
                    .name("studio-inspect".into())
                    .spawn(move || {
                        let live = plan.connect()?;
                        let declaration = live.declaration.clone();
                        live.close()?;
                        Ok(declaration)
                    })
                    .map_err(why)?;
                self.history.connector = Some(Job {
                    worker,
                    grant: None,
                    identity,
                    details,
                    _settings: settings,
                });
                self.busy = Some(false);
                return Ok(None);
            }
            let declaration = pending.shown["declaration"].as_str().ok_or(STALE)?;
            let purpose = purpose(&plan, declaration)?;
            let s = subject(&plan, &purpose);
            let tool = plan.tool(declaration);
            let action = Action::Tool(&tool);
            let expires = pending.shown["page"]["offer"]["expires"]
                .as_i64()
                .ok_or(STALE)?;
            let offer = book.offer(&s, &action, expires).map_err(why)?;
            let shown = host.query(STRAND, "present", json!({"offer":offer.value()}))?;
            if shown["ok"] != pending.shown["page"] {
                return Err(STALE.into());
            }
            let decision = host.query(
                STRAND,
                "decide",
                json!({"expected":shown["ok"],"remember":true}),
            )?;
            let n = decision["ok"].as_i64().ok_or(STALE)?;
            host.save_history()?;
            if book.approve(offer, &s, &action).map_err(why)? != n {
                return Err(STALE.into());
            }
            (n, book.proof(n, &s, &action).map_err(why)?, purpose)
        } else {
            // The saved digest only supplies a candidate. Both ledgers must agree
            // before even launching the executable. Re-read the live table afterwards.
            let mut found = None;
            for index in (0..total).rev() {
                let prior = host.query(STRAND, "history", json!({"index":index}))?;
                let a = &prior["approval"];
                let b = &a["binding"];
                let Some(p) = b["purpose"].as_str() else {
                    return Err(STALE.into());
                };
                let Some(d) = p.strip_prefix(&plan.purpose) else {
                    continue;
                };
                if b["scope"]["publisher"] != plan.publisher {
                    continue;
                }
                let p = purpose(&plan, d)?;
                let s = subject(&plan, &p);
                let tool = plan.tool(d);
                let action = Action::Tool(&tool);
                if book.binding(&s, &action).map_err(why)? != *b {
                    continue;
                }
                let n = a["serial"].as_i64().ok_or(STALE)?;
                if let Ok(proof) = book.proof(n, &s, &action) {
                    if host.query(STRAND, "latest", json!({"binding":b}))? == n {
                        found = Some((n, proof, p));
                    }
                }
                break;
            }
            let Some(grant) = found else {
                return self
                    .connector_offer(raw, json!({"stage":"inspect","details":details}))
                    .map(Some);
            };
            grant
        };
        if host.query(STRAND, "may_request", json!({"proof":proof}))? != true {
            return Err(STALE.into());
        }
        host.save_history()?;
        if self.studio.as_mut().ok_or(STALE)?.query(
            "xide.Studio",
            "claim_connector",
            identity.clone(),
        )? != true
        {
            return Err(STALE.into());
        }
        let book = Arc::new(book);
        let service = book.clone();
        let worker = thread::Builder::new()
            .name("studio-tool".into())
            .spawn(move || {
                let live = plan.connect()?;
                let answer = service.call_tool(
                    serial,
                    &subject(&plan, &purpose),
                    &live,
                    &plan.method,
                    &plan.arguments,
                );
                live.close()?;
                let body = answer.map_err(|_| Failure::Denied)?.to_string();
                if body.len() > 8 << 20 {
                    return Err(Failure::Denied);
                }
                Ok(body)
            })
            .map_err(|e| {
                self.studio = None;
                why(e)
            })?;
        self.history.connector = Some(Job {
            worker,
            grant: Some(Grant {
                book,
                host,
                serial,
                proof,
            }),
            identity,
            details,
            _settings: settings,
        });
        self.busy = Some(false);
        Ok(None)
    }

    fn checked_offer(&mut self, mut identity: Value, details: Value, d: String) -> Result<Value> {
        let raw = identity["expected"].take();
        identity.as_object_mut().ok_or(STALE)?.remove("expected");
        if self
            .studio
            .as_mut()
            .ok_or(STALE)?
            .query("xide.Studio", "connector_plan", identity)?
            != raw
        {
            return Err(STALE.into());
        }
        let raw = raw.as_str().ok_or(STALE)?;
        let plan = Plan::read(&self.root, raw, details["address"].as_str().ok_or(STALE)?)?;
        if plan.details != details {
            return Err(STALE.into());
        }
        let mut host = self.permission_host(KIND)?;
        let book = self.scoped_book(KIND, false)?;
        let expiry = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(why)?
            .as_millis() as i64
            + 604800000;
        let p = purpose(&plan, &d)?;
        let tool = plan.tool(&d);
        let offer = book
            .offer(&subject(&plan, &p), &Action::Tool(&tool), expiry)
            .map_err(why)?;
        let preview = host.query(STRAND, "preview", json!({"offer":offer.value()}))?;
        let page = preview.get("ok").ok_or(STALE)?;
        self.connector_offer(
            raw,
            json!({"stage":"approve","details":details,"declaration":d,"page":page}),
        )
    }

    pub(in crate::bridge) fn poll_connector(&mut self) -> Result<bool> {
        let Some(ref job) = self.history.connector else {
            return Ok(false);
        };
        if !job.worker.is_finished() {
            return Ok(true);
        }
        let Job {
            worker,
            grant,
            mut identity,
            details,
            _settings,
        } = self.history.connector.take().ok_or(STALE)?;
        let reply = worker
            .join()
            .unwrap_or(Err(Failure::Uncertain))
            .map_err(|_| STALE.to_string());
        let Some(mut g) = grant else {
            self.busy = None;
            let listing = reply.and_then(|d| self.checked_offer(identity, details, d));
            match listing {
                Ok(page) => post(json!({"event":"answer","review":true,"listing":page,"text":""})),
                Err(_) => {
                    self.studio = None;
                    return Err(
                        "未能核实只读声明、配置或服务退出。没有调用工具，已停止本轮。".into(),
                    );
                }
            }
            return Ok(true);
        };
        let confirmed = reply.is_ok()
            && self.document.unchanged().unwrap_or(false)
            && g.host
                .query(STRAND, "used", json!({"proof":g.proof}))
                .is_ok_and(|v| v == true)
            && g.host.save_history().is_ok();
        if !confirmed && g.withdraw().is_err() {
            self.studio = None;
            return Err("服务执行和撤权未确认，请检查授权记录和工具状态。".into());
        }
        identity["confirmed"] = json!(confirmed);
        identity["output"] = json!(if confirmed {
            reply.unwrap_or_default()
        } else {
            String::new()
        });
        self.studio.as_mut().ok_or(STALE)?.call(
            1,
            "xide.Studio",
            "finish_connector",
            identity,
            600000,
        )?;
        self.poll = Some(Instant::now());
        Ok(true)
    }

    pub(super) fn stop_connector(&mut self) -> Result<()> {
        if let Some(mut job) = self.history.connector.take() {
            post(json!({"event":"phase","text":"正在停止连接器并等待回收"}));
            let withdrawn = job.grant.as_mut().map(Grant::withdraw).transpose();
            let result = job
                .worker
                .join()
                .map_err(|_| "连接器线程异常退出，请核对进程。")?;
            withdrawn?;
            if matches!(result, Err(Failure::Uncertain)) {
                return Err("连接器进程退出未确认，请检查本机进程。".into());
            }
            if let Some(g) = job.grant {
                if !g.book.drain(g.serial, WAIT).unwrap_or(false) {
                    return Err(STALE.into());
                }
            }
        }
        Ok(())
    }
}
