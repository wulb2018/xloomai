//! Only the trusted desktop may inspect this profile's local approval history.
//! Paths come from a pending Studio action. The page only returns an opaque ticket.
use super::{json, post, why, Host, Result, Session, Value};
use std::{
    os::windows::fs::MetadataExt,
    path::Path,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use x_agent::{Response, Tools};
use x_runtime::{
    consent::{Action, Book, DirectoryBook, Leaf, Provider, Request, Subject},
    Runtime,
};

const STRAND: &str = "recovery.Permissions";
const IMAGE: &str = "recovery.Permissions.xs";

#[derive(Default)]
pub(super) struct History {
    ticket: u64,
    pending: Option<Pending>,
    visible: Option<(bool, i64, Value)>,
}

impl Host {
    fn save_history(&mut self) -> Result<()> {
        self.query_id = self.query_id.checked_add(1).ok_or("调用序号已用尽")?;
        self.send(json!({"id":self.query_id,"op":"save"}))?;
        if self.response()?.is_null() {
            Ok(())
        } else {
            Err("保存结果未确认".into())
        }
    }
}

impl Session {
    pub(super) fn history_available(&self) -> bool {
        self._bundle.is_none()
            && !self.bin.join("release.json").exists()
            && self.bin.join(IMAGE).is_file()
    }

    pub(super) fn permission_request(&mut self, request: &Value) {
        self.history.clear_offer();
        if request["action"] == "dismiss" {
            self.history.visible = None;
            return;
        }
        let result = self.history_page(request);
        let mut event = json!({"event":"permissions","request":request["request"]});
        match result {
            Ok(page) => {
                event["page"] = page;
                event["ticket"] = json!(self.history.ticket.to_string());
            }
            Err(why) => event["error"] = json!(why),
        }
        post(event);
    }

    fn history_page(&mut self, request: &Value) -> Result<Value> {
        let visible = self.history.visible.take();
        let old = self.history.ticket.to_string();
        self.history.ticket = self.history.ticket.checked_add(1).ok_or("页面编号已用尽")?;
        if !self.history_available() || self.busy.is_some() || self.dictation.is_some() {
            return Err("当前无法查看本地授权记录。".into());
        }
        let stale = "授权记录已变化，请重新查看。";
        let action = request["action"].as_str().unwrap_or("");
        let read = match request["kind"].as_str() {
            Some("read") => true,
            Some("names") | None => false,
            _ => return Err(stale.into()),
        };
        let (index, expected) = if action == "open" {
            (-1, None)
        } else {
            if request["ticket"].as_str() != Some(old.as_str()) {
                return Err(stale.into());
            }
            let (was_read, index, seen) = visible.ok_or(stale)?;
            if read != was_read {
                return Err(stale.into());
            }
            match action {
                "older" if index > 0 => (index - 1, None),
                "newer" => (index + 1, None),
                "withdraw" => (index, Some(seen)),
                _ => return Err(stale.into()),
            }
        };
        let mut host = self.permission_host(read)?;
        if let Some(seen) = expected {
            let uncertain = "本地撤销结果未确认，请重新查看并核对提供方。";
            let scope = &seen["approval"]["binding"]["scope"];
            if read || scope["provider"] == "local-directory-v1" && scope["principal"] == SPACE {
                if read
                    && (scope["provider"] != "local-read-file-v1"
                        || scope["principal"] != READ_SPACE)
                {
                    return Err(stale.into());
                }
                let serial = seen["approval"]["serial"].as_i64().ok_or(stale)?;
                let current = host.query(STRAND, "history", json!({"index":index}))?;
                if current != seen {
                    return Err(stale.into());
                }
                if read {
                    self.reader(false)?
                        .withdraw(serial)
                        .map_err(|_| uncertain)?;
                } else {
                    self.book(false)?.withdraw(serial).map_err(|_| uncertain)?;
                }
            }
            if host
                .query(STRAND, "withdraw_visible", json!({"expected":seen}))
                .map_err(|_| uncertain)?
                != true
            {
                return Err(stale.into());
            }
            host.save_history().map_err(|_| uncertain)?;
        }
        let mut reply = host
            .query(STRAND, "browse", json!({"index":index}))
            .map_err(|_| stale)?;
        let page = reply.get_mut("ok").ok_or(stale)?;
        if page["record_seen"].is_object() {
            self.history.visible = Some((
                read,
                page["index"].as_i64().ok_or(stale)?,
                page["record_seen"].clone(),
            ));
        }
        Ok(page.take())
    }
}

const LIST: &str = "xide.Listing";
const READ_SPACE: &str = "xstudio-read";
const SPACE: &str = "xstudio-local";
const STALE: &str = "目标、项目、模型或审批已变化。请重新申请。";
const WAIT: Duration = Duration::from_secs(5);

struct Pending {
    read: bool,
    token: String,
    plan: String,
    shown: Value,
    created: Instant,
}
impl History {
    pub(super) fn clear_offer(&mut self) {
        self.pending = None;
    }
}

impl Session {
    fn permission_host(&self, read: bool) -> Result<Host> {
        let dir = self.root.join(if read {
            "read-permissions"
        } else {
            "permissions"
        });
        Host::start(
            &self.bin,
            &[
                "--state".into(),
                dir.to_str().ok_or("授权目录路径无法表示")?.into(),
                IMAGE.into(),
            ],
        )
        .map_err(|_| "授权记录被占用或无法读取，请稍后重试。".into())
    }

    fn reader(&self, first: bool) -> Result<Book> {
        let path = self.root.join("read.book");
        if first && !path.try_exists().map_err(why)? {
            Book::create(&path, READ_SPACE, Provider::ReadFile)
        } else {
            Book::recover(&path, READ_SPACE, Provider::ReadFile)
        }
        .map_err(|_| "文件读取记录不可用，请检查原件或稍后重试。".into())
    }

    fn book(&self, first: bool) -> Result<DirectoryBook> {
        let path = self.root.join("directory.book");
        if first && !path.try_exists().map_err(why)? {
            DirectoryBook::create(&path, SPACE)
        } else {
            DirectoryBook::recover(&path, SPACE)
        }
        .map_err(|_| "目录提供方记录不可用，请检查原件或稍后重试。".into())
    }

    pub(super) fn listing_review(&mut self, message: &Value) -> Result<bool> {
        if !self.history_available() || !self.bin.join("xide.Listing.xs").is_file() {
            return Ok(false);
        }
        self.history.clear_offer();
        let read = message
            .as_str()
            .is_some_and(|m| m.starts_with("请求确认 · read_computer_file\n"));
        match self.listing(read, None) {
            Ok(Some(description)) => {
                post(json!({"event":"answer","text":message,"review":true,"listing":description}));
            }
            Ok(None) => {}
            Err(e) => {
                post(
                    json!({"event":"answer","text":format!("{}\n仅可单次确认。{e}",message.as_str().unwrap_or("")),"review":true}),
                );
            }
        }
        Ok(true)
    }

    pub(super) fn remember_listing(&mut self, request: &Value) -> Result<()> {
        let pending = self.history.pending.take().ok_or(STALE)?;
        if request["ticket"].as_str() != Some(pending.token.as_str())
            || pending.created.elapsed() > Duration::from_secs(300)
            || !self.history_available()
        {
            return Err(STALE.into());
        }
        self.listing(pending.read, Some(pending))?;
        Ok(())
    }

    fn listing(&mut self, read: bool, approved: Option<Pending>) -> Result<Option<Value>> {
        self.verify_selection(false)?;
        let (_config_guard, unchanged) = self.document.lock()?;
        if !unchanged {
            return Err(STALE.into());
        }
        let profile = self.profile_identity()?;
        let id = &self.config.chat.selected;
        let model = self
            .config
            .chat
            .profiles
            .get(id)
            .and_then(|v| v.first())
            .ok_or("请先选定模型。")?;
        let v = self.vendor(id)?;
        let mut identity = json!({
            "link":{"id":id,"url":v.url,"anthropic":v.anthropic,"keyed":v.keyed,
                "effort":self.config.efforts.get(id).map_or("",String::as_str)},
            "model":model,"profile":profile
        });
        let plan = self.studio.as_mut().ok_or(STALE)?.query(
            "xide.Studio",
            if read { "reading_plan" } else { "listing_plan" },
            identity.clone(),
        )?;
        let raw = plan
            .as_str()
            .ok_or("仅支持已保存项目的普通目录列名或非敏感 txt、md 正文。")?;
        let [app, provider, engine, path, _, source]: [String; 6] =
            serde_json::from_str(raw).map_err(why)?;
        let target = Path::new(&path);
        let dir = if read {
            target.parent().ok_or(STALE)?
        } else {
            target
        };
        if !dir.is_absolute()
            || !dir.is_dir()
            || path.chars().any(|c| {
                c.is_control() || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
            })
        {
            return Err(STALE.into());
        }
        // Do not persist access through a junction, short alias or the profile itself.
        for part in target.ancestors() {
            if part.symlink_metadata().map_err(why)?.file_attributes() & 0x400 != 0 {
                return Err("链接目录不能记住授权。".into());
            }
        }
        let absolute = target.canonicalize().map_err(why)?;
        let actual = absolute
            .to_str()
            .and_then(|p| p.strip_prefix(r"\\?\"))
            .ok_or(STALE)?;
        if !actual.eq_ignore_ascii_case(&path.replace('/', r"\"))
            || absolute.starts_with(self.root.canonicalize().map_err(why)?)
        {
            return Err("仅支持普通本地目录。".into());
        }
        let publisher = format!("{source}/{provider}");
        let purpose = if read {
            format!("向 {} 的 {engine} 发送 {path} 的文本内容", v.address()?.0)
        } else {
            format!(
                "向 {} 的 {engine} 发送 {path} 的本层文件和目录名称",
                v.address()?.0
            )
        };
        let req = Request {
            principal: SPACE,
            app: &app,
            publisher: &publisher,
            purpose: &purpose,
            strand: LIST,
            key: "directory",
            directory: dir,
            policy_version: 1,
            generation: 1,
            sensitive: false,
            delegated: false,
            preview: false,
        };
        let mut host = self.permission_host(read)?;
        let last = host.query(STRAND, "browse", json!({"index":-1}))?;
        let total = last["ok"]["total"].as_i64().ok_or(STALE)?;
        let first = total == 0 && approved.is_none();
        let subject = Subject {
            principal: READ_SPACE,
            app: &app,
            publisher: &publisher,
            version: &source,
            purpose: &purpose,
            policy_version: 1,
            generation: 1,
            verified: true,
            sensitive: false,
            delegated: false,
            preview: false,
        };
        let leaf = Leaf {
            directory: dir,
            name: target.file_name().and_then(|s| s.to_str()).ok_or(STALE)?,
            max_bytes: 65536,
        };
        let action = Action::ReadFile(&leaf);
        enum Local {
            Names(DirectoryBook),
            Text(Book),
        }
        let mut book = if read {
            Local::Text(self.reader(first)?)
        } else {
            Local::Names(self.book(first)?)
        };
        let proof_for = |book: &Local, n| match book {
            Local::Text(b) => b.proof(n, &subject, &action),
            Local::Names(b) => b.proof(n, &req),
        };
        let expires = if let Some(pending) = &approved {
            if pending.plan != raw {
                return Err(STALE.into());
            }
            pending.shown["offer"]["expires"].as_i64().ok_or(STALE)?
        } else {
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_err(why)?
                .as_millis() as i64;
            now + 7 * 24 * 3600 * 1000
        };
        let offer = match &book {
            Local::Text(b) => b.offer(&subject, &action, expires),
            Local::Names(b) => b.offer(&req, expires),
        }
        .map_err(why)?;
        let value = offer.value();
        if value["evidence"]["serial"] != total + 1 {
            return Err("审批双方记录不一致，请核对。".into());
        }
        let previous = host.query(
            STRAND,
            "latest",
            json!({"binding":value["evidence"]["binding"]}),
        )?;
        let mut existing = None;
        if let Some(n) = previous.as_i64() {
            if let Ok(proof) = proof_for(&book, n) {
                let ok = host.query(STRAND, "may_request", json!({"proof":proof}))?;
                host.save_history()?;
                if ok == true {
                    existing = Some(n)
                }
            }
        }
        let serial = if let Some(n) = existing {
            if approved.is_some() {
                return Err(STALE.into());
            }
            n
        } else {
            let operation = if approved.is_some() {
                "present"
            } else {
                "preview"
            };
            let mut reply = host.query(STRAND, operation, json!({"offer":value}))?;
            let page = reply.get_mut("ok").ok_or(STALE)?.take();
            let Some(pending) = approved else {
                // No directory handle or exclusive book lock is held while the user reads.
                self.history.ticket = self.history.ticket.checked_add(1).ok_or(STALE)?;
                let token = self.history.ticket.to_string();
                self.history.pending = Some(Pending {
                    read,
                    token: token.clone(),
                    plan: raw.to_owned(),
                    shown: page.clone(),
                    created: Instant::now(),
                });
                return Ok(Some(json!({"ticket":token,"path":path,"page":page})));
            };
            if page != pending.shown {
                return Err(STALE.into());
            }
            let decision =
                host.query(STRAND, "decide", json!({"expected":page,"remember":true}))?;
            let serial = decision["ok"].as_i64().ok_or(STALE)?;
            host.save_history()?;
            if match &mut book {
                Local::Text(b) => b.approve(offer, &subject, &action),
                Local::Names(b) => b.approve(offer, &req),
            }
            .map_err(why)?
                != serial
            {
                return Err(STALE.into());
            }
            serial
        };
        let proof = proof_for(&book, serial).map_err(why)?;
        if existing.is_none() {
            if host.query(STRAND, "may_request", json!({"proof":proof}))? != true {
                return Err(STALE.into());
            }
            host.save_history()?;
        }
        let result = match &mut book {
            Local::Text(b) => {
                let bytes = b
                    .read_file(serial, &subject, &leaf)
                    .map_err(|_| "无法读取该文件或超过 64 KiB。")?;
                let content = String::from_utf8(bytes).map_err(|_| "仅允许 UTF-8 文本。")?;
                if content.contains('\0') {
                    return Err("不允许二进制数据。".into());
                }
                json!(content)
            }
            Local::Names(book) => {
                let rt = Runtime::new()?;
                book.with_directory(serial, &req, &rt, WAIT, || {
                    let strand = rt.weave(&self.bin.join("xide.Listing.xs"))?;
                    if !rt.run_until(WAIT, |r| !r.has_pending())
                        || rt.strand_name(strand).as_deref() != Some(LIST)
                    {
                        return Err(STALE.into());
                    }
                    let Response::Value(mut response) =
                        Tools::bind(&rt, strand)?.call_within("names", "{}", None, Some(WAIT))?
                    else {
                        return Err(STALE.into());
                    };
                    response
                        .get_mut("ok")
                        .map(Value::take)
                        .ok_or_else(|| "无法列出目录。".into())
                })?
            }
        };
        if proof_for(&book, serial).map_err(why)? != proof
            || host.query(STRAND, "used", json!({"proof":proof}))? != true
        {
            return Err(STALE.into());
        }
        host.save_history()?;
        identity["expected"] = plan;
        identity[if read { "content" } else { "names" }] = result;
        self.studio.as_mut().ok_or(STALE)?.call(
            1,
            "xide.Studio",
            if read {
                "reading_result"
            } else {
                "listing_result"
            },
            identity,
            600000,
        )?;
        self.poll = Some(Instant::now());
        self.busy = Some(false);
        Ok(None)
    }
}
