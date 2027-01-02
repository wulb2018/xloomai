//! Local MCP approval. Inspection and execution are distinct user decisions.
mod local;
use super::{
    json, post, why, Action, Book, Host, Kind, Pending, Result, Session, Subject, Value, stale_message,
    STRAND, WAIT,
};
use local::{Failure, Plan};
use std::{
    fs::File,
    sync::Arc,
    thread::{self, JoinHandle},
    time::Instant,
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
            return Err(stale_message().into());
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

fn subject<'a>(principal: &'a str, plan: &'a Plan, purpose: &'a str) -> Subject<'a> {
    Subject {
        principal,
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
fn guidance(host: &mut Host, provider: &str, plan: &Plan) -> Result<Value> {
    let d = &plan.details;
    host.scope_for(json!({
        "provider":provider,"app":plan.project,"address":d["address"],"model":d["model"],
        "path":plan.target,"program":d["command"],"server":d["server"],"method":plan.method
    }))
}

fn purpose(prefix: &str, declaration: &str) -> Result<String> {
    if declaration.len() != 64 || !declaration.bytes().all(|c| c.is_ascii_hexdigit()) {
        return Err(stale_message().into());
    }
    Ok(format!("{prefix}{declaration}"))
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
        let plan = Plan::read(crate::place::here().home(), raw, address)?;
        identity["expected"] = json!(raw);
        let details = plan.details.clone();
        let source = self.history.source(KIND)?.clone();
        let mut host = self.permission_host(&source)?;
        let (book, total) = self.scoped_book(
            &source,
            &mut host,
            super::BookUse::request(approved.is_some()),
        )?;
        let prompt = guidance(&mut host, &source.provider, &plan)?;
        let prefix = prompt["prefix"].as_str().ok_or(stale_message())?;
        let (serial, proof, purpose) = if let Some(pending) = approved {
            if pending.plan != raw || pending.shown["details"] != details {
                return Err(stale_message().into());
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
            let declaration = pending.shown["declaration"].as_str().ok_or(stale_message())?;
            let purpose = purpose(prefix, declaration)?;
            let s = subject(&source.principal, &plan, &purpose);
            let tool = plan.tool(declaration);
            let action = Action::Tool(&tool);
            let expires = pending.shown["page"]["offer"]["expires"]
                .as_i64()
                .ok_or(stale_message())?;
            let offer = book.offer(&s, &action, expires).map_err(why)?;
            let value = offer.value();
            host.approval(&value, Some(&pending.shown["page"]))?;
            let n = value["evidence"]["serial"].as_i64().ok_or(stale_message())?;
            if book.approve(offer, &s, &action).map_err(why)? != n {
                return Err(stale_message().into());
            }
            (n, book.proof(n, &s, &action).map_err(why)?, purpose)
        } else {
            // The saved digest only supplies a candidate. Both ledgers must agree
            // before even launching the executable. Re-read the live table afterwards.
            let mut found = None;
            let mut before = total;
            while before > 0 {
                let prior=host.query(STRAND,"prior_candidate",json!({
                    "app":plan.project,"publisher":plan.publisher,"prefix":prefix,"path":"","before":before
                }))?;
                if prior.is_null() {
                    break;
                }
                before = prior["index"]
                    .as_i64()
                    .filter(|i| (0..before).contains(i))
                    .ok_or(stale_message())?;
                let a = &prior["approval"];
                let b = &a["binding"];
                let d = prior["value"].as_str().ok_or(stale_message())?;
                let p = purpose(prefix, d)?;
                let s = subject(&source.principal, &plan, &p);
                let tool = plan.tool(d);
                let action = Action::Tool(&tool);
                if book.binding(&s, &action).map_err(why)? != *b {
                    continue;
                }
                let n = a["serial"].as_i64().ok_or(stale_message())?;
                if let Ok(proof) = book.proof(n, &s, &action) {
                    if host.query(STRAND, "latest", json!({"binding":b}))? == n {
                        found = Some((n, proof, p));
                    }
                }
                break;
            }
            let Some(grant) = found else {
                return self
                    .connector_offer(
                        raw,
                        json!({"stage":"inspect","details":details,"prompt":prompt}),
                    )
                    .map(Some);
            };
            grant
        };
        if host.query(STRAND, "may_request", json!({"proof":proof}))? != true {
            return Err(stale_message().into());
        }
        host.save_history()?;
        if self.studio.as_mut().ok_or(stale_message())?.query(
            "xide.Studio",
            "claim_connector",
            identity.clone(),
        )? != true
        {
            return Err(stale_message().into());
        }
        let book = Arc::new(book);
        let service = book.clone();
        let worker = thread::Builder::new()
            .name("studio-tool".into())
            .spawn(move || {
                let live = plan.connect()?;
                let answer = service.call_tool(
                    serial,
                    &subject(&source.principal, &plan, &purpose),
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
        identity.as_object_mut().ok_or(stale_message())?.remove("expected");
        if self
            .studio
            .as_mut()
            .ok_or(stale_message())?
            .query("xide.Studio", "connector_plan", identity)?
            != raw
        {
            return Err(stale_message().into());
        }
        let raw = raw.as_str().ok_or(stale_message())?;
        let plan = Plan::read(
            crate::place::here().home(),
            raw,
            details["address"].as_str().ok_or(stale_message())?,
        )?;
        if plan.details != details {
            return Err(stale_message().into());
        }
        let source = self.history.source(KIND)?;
        let mut host = self.permission_host(source)?;
        let (book, _) = self.scoped_book(source, &mut host, super::BookUse::Confirm)?;
        let expiry = host.offer_expiry()?;
        let prompt = guidance(&mut host, &source.provider, &plan)?;
        let p = purpose(prompt["prefix"].as_str().ok_or(stale_message())?, &d)?;
        let tool = plan.tool(&d);
        let offer = book
            .offer(
                &subject(&source.principal, &plan, &p),
                &Action::Tool(&tool),
                expiry,
            )
            .map_err(why)?;
        let page = host.approval(&offer.value(), None)?;
        self.connector_offer(
            raw,
            json!({"stage":"approve","details":details,"declaration":d,"page":page,"prompt":prompt}),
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
        } = self.history.connector.take().ok_or(stale_message())?;
        let reply = worker
            .join()
            .unwrap_or(Err(Failure::Uncertain))
            .map_err(|_| stale_message().to_string());
        let Some(mut g) = grant else {
            self.busy = None;
            let listing = reply.and_then(|d| self.checked_offer(identity, details, d));
            match listing {
                Ok(page) => post(json!({"event":"answer","review":true,"listing":page,"text":""})),
                Err(_) => {
                    self.studio = None;
                    return Err(
                        x_ide_text::t!("未能核实只读声明、配置或服务退出。没有调用工具，已停止本轮。").into(),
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
            return Err(x_ide_text::t!("服务执行和撤权未确认，请检查授权记录和工具状态。").into());
        }
        identity["confirmed"] = json!(confirmed);
        identity["output"] = json!(if confirmed {
            reply.unwrap_or_default()
        } else {
            String::new()
        });
        self.studio
            .as_mut()
            .ok_or(stale_message())?
            .turn("finish_connector", identity, 600000)?;
        self.poll = Some(Instant::now());
        Ok(true)
    }

    pub(super) fn stop_connector(&mut self) -> Result<()> {
        if let Some(mut job) = self.history.connector.take() {
            post(json!({"event":"phase","text":x_ide_text::t!("正在停止连接器并等待回收")}));
            let withdrawn = job.grant.as_mut().map(Grant::withdraw).transpose();
            let result = job
                .worker
                .join()
                .map_err(|_| x_ide_text::t!("连接器线程异常退出，请核对进程。"))?;
            withdrawn?;
            if matches!(result, Err(Failure::Uncertain)) {
                return Err(x_ide_text::t!("连接器进程退出未确认，请检查本机进程。").into());
            }
            if let Some(g) = job.grant {
                if !g.book.drain(g.serial, WAIT).unwrap_or(false) {
                    return Err(stale_message().into());
                }
            }
        }
        Ok(())
    }
}
