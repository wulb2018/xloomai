//! Only the trusted desktop may inspect this profile's local approval history.
//! Paths come from a pending Studio action. The page only returns an opaque ticket.
mod connector;
mod program;
mod tree;
use super::{json, post, why, Host, Result, Session, Value};
use serde::{Deserialize, Serialize};
use std::{
    os::windows::fs::MetadataExt,
    path::Path,
    time::{Duration, Instant},
};
use x_agent::{Response, Tools};
use x_runtime::{
    consent::{Action, Book, DirectoryBook, Leaf, Provider, Request, Subject},
    Runtime,
};

const STRAND: &str = "recovery.Permissions";
const IMAGE: &str = "recovery.Permissions.xs";

// A delayed click from a different window or a restarted profile must not
// match an unrelated approval, even if both windows show their first prompt.
fn new_ticket() -> Result<String> {
    Ok(format!(
        "{:?}",
        unsafe { windows::Win32::System::Com::CoCreateGuid() }.map_err(why)?
    ))
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Category {
    kind: Kind,
    title: String,
}

pub(super) struct History {
    categories: [Category; 9],
    connector: Option<connector::Job>,
    running: Option<program::Running>,
    ticket: String,
    pending: Option<Pending>,
    visible: Option<(Kind, i64, Value)>,
}

impl Host {
    fn offer_expiry(&mut self) -> Result<i64> {
        self.query(STRAND, "offer_expiry", json!({}))?
            .as_i64()
            .ok_or_else(|| "无法核对授权期限，请检查系统时间。".into())
    }

    // The original page is kept by the trusted host. Never build it from a click.
    fn approval(&mut self, offer: &Value, expected: Option<&Value>, once: bool) -> Result<Value> {
        let mut reply = self.query(
            STRAND,
            "authorize",
            json!({"offer":offer,"expected":expected,"once":once}),
        )?;
        let page = reply.get_mut("ok").ok_or(STALE)?.take();
        if page["offer"] != *offer || expected.is_some_and(|seen| *seen != page) {
            return Err(STALE.into());
        }
        if expected.is_some() && !once {
            self.save_history()?;
        }
        Ok(page)
    }

    fn scope_for(&mut self, info: Value) -> Result<Value> {
        let mut reply = self.query(STRAND, "scope_for", info)?;
        reply
            .get_mut("ok")
            .map(Value::take)
            .ok_or_else(|| STALE.into())
    }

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
                event["ticket"] = json!(self.history.ticket.clone());
            }
            Err(why) => event["error"] = json!(why),
        }
        post(event);
    }

    fn history_page(&mut self, request: &Value) -> Result<Value> {
        let visible = self.history.visible.take();
        let old = self.history.ticket.clone();
        self.history.ticket = new_ticket()?;
        if !self.history_available() || self.busy.is_some() || self.dictation.is_some() {
            return Err("当前无法查看本地授权记录。".into());
        }
        let stale = "授权记录已变化，请重新查看。";
        let action = request["action"].as_str().unwrap_or("");
        // Old windows may omit the category. A malformed value must never
        // redirect a withdrawal to the default book.
        let kind = match request.get("kind") {
            None => self.history.categories[0].kind,
            Some(Value::String(name)) => serde_json::from_value(json!(name)).map_err(|_| stale)?,
            _ => return Err(stale.into()),
        };
        let (index, seen) = if action == "open" {
            (-1, None)
        } else {
            if request["ticket"].as_str() != Some(old.as_str()) {
                return Err(stale.into());
            }
            let (previous_kind, index, seen) = visible.ok_or(stale)?;
            if kind != previous_kind {
                return Err(stale.into());
            }
            (index, Some(seen))
        };
        let mut host = self.permission_host(kind)?;
        let mut reply = host.query(
            STRAND,
            "navigate",
            json!({
                "action":action,"index":index,"seen":seen,
                "provider":kind.provider(),"principal":kind.principal()
            }),
        )?;
        let step = reply.get_mut("ok").ok_or(stale)?;
        let mut page = step["page"].take();
        if step["withdraw"] == true {
            let uncertain = "本地撤销结果未确认，请重新查看并核对提供方。";
            let expected = seen.as_ref().ok_or(stale)?;
            if action != "withdraw" || page["record_seen"] != *expected || page["index"] != index {
                return Err(stale.into());
            }
            let scope = &expected["approval"]["binding"]["scope"];
            if scope["provider"] == kind.provider() && scope["principal"] == kind.principal() {
                let serial = expected["approval"]["serial"].as_i64().ok_or(stale)?;
                if step["provider_serial"] != serial {
                    return Err(stale.into());
                }
                if kind != Kind::Names {
                    let book = self.scoped_book(kind, false)?;
                    book.withdraw(serial).map_err(|_| uncertain)?;
                    if !book.drain(serial, WAIT).map_err(|_| uncertain)? {
                        return Err(uncertain.into());
                    }
                } else {
                    self.book(false)?.withdraw(serial).map_err(|_| uncertain)?;
                }
            } else if kind != Kind::Names || !step["provider_serial"].is_null() {
                // The original directory history can contain local-only decisions.
                return Err(stale.into());
            }
            if host
                .query(STRAND, "withdraw_visible", json!({"expected":expected}))
                .map_err(|_| uncertain)?
                != true
            {
                return Err(uncertain.into());
            }
            host.save_history().map_err(|_| uncertain)?;
            let mut current = host
                .query(STRAND, "browse", json!({"index":index}))
                .map_err(|_| uncertain)?;
            page = current.get_mut("ok").ok_or(uncertain)?.take();
            if page["state"] != "withdrawn" {
                return Err(uncertain.into());
            }
        } else if action == "withdraw" {
            return Err(stale.into());
        }
        page["note"] = step["note"].take();
        if page["record_seen"].is_object() {
            self.history.visible = Some((
                kind,
                page["index"].as_i64().ok_or(stale)?,
                page["record_seen"].clone(),
            ));
        }
        Ok(page.take())
    }
}

const LIST: &str = "xide.Listing";
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Kind {
    Names,
    Connector,
    Read,
    ReadTree,
    WriteTree,
    Create,
    Write,
    Program,
    Command,
}

impl Kind {
    fn native(self) -> bool {
        matches!(self, Self::Program | Self::Command)
    }
    fn writing(self) -> bool {
        matches!(self, Self::Create | Self::Write)
    }
    fn principal(self) -> &'static str {
        match self {
            Self::Names => SPACE,
            Self::Connector => "xstudio-connector",
            Self::Program => "xstudio-program",
            Self::Command => "xstudio-command",
            Self::ReadTree => "xstudio-tree-read",
            Self::WriteTree => "xstudio-tree-write",
            Self::Read => "xstudio-read",
            Self::Create => "xstudio-create",
            Self::Write => "xstudio-write",
        }
    }
    fn provider(self) -> &'static str {
        match self {
            Self::Names => "local-directory-v1",
            Self::Connector => "connector-tool-v1",
            Self::Program => "local-program-v1",
            Self::Command => "local-command-v1",
            Self::ReadTree => "local-tree-read-v1",
            Self::WriteTree => "local-tree-write-v1",
            Self::Read => "local-read-file-v1",
            Self::Create => "local-create-file-v1",
            Self::Write => "local-write-file-v1",
        }
    }
}

const SPACE: &str = "xstudio-local";
const STALE: &str = "目标、项目、模型或审批已变化。请重新申请。";
const WAIT: Duration = Duration::from_secs(5);

struct Pending {
    tree: Option<Value>,
    kind: Kind,
    token: String,
    plan: String,
    shown: Value,
    created: Instant,
}
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Stage {
    Initial,
    Exact,
    Directory,
    Single,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum DesktopApproval {
    Ordinary,
    Scoped { plan: String, tree: bool },
}

impl History {
    pub(super) fn load(settings: &mut Host) -> Result<Self> {
        let categories: [Category; 9] =
            serde_json::from_value(settings.settings("approval_catalog", json!({}))?)
                .map_err(why)?;
        for (i, item) in categories.iter().enumerate() {
            if item.title.trim().is_empty()
                || item.title.len() > 128
                || item.title.contains(char::is_control)
                || categories[..i]
                    .iter()
                    .any(|old| old.kind == item.kind || old.title == item.title)
            {
                return Err("本地授权分类无效。".into());
            }
        }
        Ok(Self {
            categories,
            connector: None,
            running: None,
            ticket: String::new(),
            pending: None,
            visible: None,
        })
    }

    pub(super) fn categories(&self) -> Value {
        json!(self.categories)
    }

    pub(super) fn write_pending(&self) -> bool {
        self.pending.as_ref().is_some_and(|p| p.kind.writing())
    }
    pub(super) fn clear_offer(&mut self) {
        self.pending = None;
    }
}

impl Session {
    fn permission_host(&self, kind: Kind) -> Result<Host> {
        let dir = self.root.join(match kind {
            Kind::Connector => "connector-permissions",
            Kind::Program => "program-permissions",
            Kind::Command => "command-permissions",
            Kind::ReadTree => "tree-read-permissions",
            Kind::WriteTree => "tree-write-permissions",
            Kind::Read => "read-permissions",
            Kind::Create => "create-permissions",
            Kind::Write => "write-permissions",
            Kind::Names => "permissions",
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

    fn scoped_book(&self, kind: Kind, first: bool) -> Result<Book> {
        let (name, provider) = match kind {
            Kind::Names => return Err(STALE.into()),
            Kind::Connector => ("connector.book", Provider::Connector),
            Kind::Program => ("program.book", Provider::Program),
            Kind::Command => ("command.book", Provider::Command),
            Kind::ReadTree => ("tree-read.book", Provider::ReadTree),
            Kind::WriteTree => ("tree-write.book", Provider::WriteTree),
            Kind::Read => ("read.book", Provider::ReadFile),
            Kind::Create => ("create.book", Provider::CreateFile),
            Kind::Write => ("write.book", Provider::WriteFile),
        };
        let path = self.root.join(name);
        if first && !path.try_exists().map_err(why)? {
            Book::create(&path, kind.principal(), provider)
        } else {
            Book::recover(&path, kind.principal(), provider)
        }
        .map_err(|_| "文件授权记录不可用，请检查原件或稍后重试。".into())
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
        let entry =
            self.studio
                .as_mut()
                .ok_or(STALE)?
                .query("xide.Studio", "approval_kind", json!({}))?;
        let kind = match entry.as_str() {
            Some("connector") => Kind::Connector,
            Some("program") => Kind::Program,
            Some("command") => Kind::Command,
            Some("read") => Kind::Read,
            Some("change") => Kind::Create,
            Some("names") => Kind::Names,
            Some("") => return Ok(false),
            _ => return Err(STALE.into()),
        };
        match self.listing(kind, None, Stage::Initial) {
            Ok(Some(description)) => {
                post(json!({"event":"answer","text":message,"review":true,"listing":description}));
            }
            Ok(None) => {}
            Err(e) if self.studio.is_none() => {
                post(json!({"event":"answer","text":e,"review":false}))
            }
            Err(e) if kind.writing() => {
                post(
                    json!({"event":"answer","text":format!("无法核对写入请求。{e}\n请核对文件并输入 /取消 结束本轮。"),"review":false}),
                );
            }
            Err(e) => {
                post(
                    json!({"event":"answer","text":format!("{}\n仅可单次确认。{e}",message.as_str().unwrap_or("")),"review":true}),
                );
            }
        }
        Ok(true)
    }

    pub(super) fn answer_listing(&mut self, request: &Value, once: bool) -> Result<()> {
        let pending = self.history.pending.take().ok_or(STALE)?;
        let ticket = request["ticket"].as_str().ok_or(STALE)?;
        let exact = ticket == pending.token;
        let directory = pending.tree.as_ref().and_then(|v| v["ticket"].as_str()) == Some(ticket);
        let elapsed = pending.created.elapsed();
        if elapsed > Duration::from_secs(300) || !self.history_available() {
            return Err(STALE.into());
        }
        // No ticket, target or page data leaves this window. X only receives
        // the result of matching the two independent receipts and the age.
        let reply = self.settings.call(
            "approval_stage",
            json!({
                "kind":pending.kind,"once":once,"exact":exact,"directory":directory,
                "elapsed_ms":elapsed.as_nanos().div_ceil(1_000_000) as u64,
            }),
        )?;
        let stage: Stage = serde_json::from_value(reply).map_err(|_| STALE)?;
        match stage {
            Stage::Exact if exact && !directory && !once => {}
            Stage::Directory if directory && !exact && !once => {}
            Stage::Single if exact && !directory && once && pending.kind.writing() => {}
            _ => return Err(STALE.into()),
        }
        self.listing(pending.kind, Some(pending), stage)?;
        Ok(())
    }

    fn claim_write(&mut self, identity: &Value, plan: &Value) -> Result<()> {
        let mut args = identity.clone();
        args["expected"] = plan.clone();
        args["execute_now"] = json!(true);
        if self
            .studio
            .as_mut()
            .ok_or(STALE)?
            .query("xide.Studio", "claim_write", args)?
            != true
        {
            return Err(STALE.into());
        }
        Ok(())
    }

    fn listing(
        &mut self,
        kind: Kind,
        approved: Option<Pending>,
        stage: Stage,
    ) -> Result<Option<Value>> {
        let (_config_guard, bound) = self.active_model(false)?;
        let v = bound.service;
        if v.id.is_empty() {
            return Err("请先选定模型。".into());
        }
        let profile = self.profile_identity()?;
        let mut identity = json!({"link":bound.link,"model":bound.policy.model,"profile":profile});
        let mut args = identity.clone();
        args["kind"] = json!(kind);
        args["stage"] = json!(stage);
        let reply =
            self.studio
                .as_mut()
                .ok_or(STALE)?
                .query("xide.Studio", "desktop_approval", args)?;
        let (plan, check_tree) = match super::checked_reply::<DesktopApproval>(reply)? {
            DesktopApproval::Ordinary if approved.is_none() => return Ok(Some(Value::Null)),
            DesktopApproval::Scoped { plan, tree } => (Value::String(plan), tree),
            _ => return Err(STALE.into()),
        };
        // A scope must never be widened, narrowed or reclassified by a reply.
        let once = stage == Stage::Single;
        let raw = plan.as_str().ok_or(STALE)?;
        if approved.as_ref().is_some_and(|p| p.plan != raw)
            || (check_tree && !(kind.writing() || kind == Kind::Read))
            || (approved.is_some() && check_tree != (stage == Stage::Directory))
        {
            return Err(STALE.into());
        }
        if kind == Kind::Connector {
            let address = v.address()?.0;
            return self.connector(identity, raw, &address, _config_guard, approved);
        }
        let [base, content] = if kind.writing() {
            serde_json::from_str::<[String; 2]>(raw).map_err(why)?
        } else {
            [raw.to_owned(), String::new()]
        };
        let ([app, provider, engine, path, _, source], native) = if kind.native() {
            let (head, info) = program::Plan::decode(kind, &self.bin, raw)?;
            (head, Some(info))
        } else {
            (
                serde_json::from_str::<[String; 6]>(&base).map_err(why)?,
                None,
            )
        };
        let target = Path::new(&path);
        let dir = if kind != Kind::Names && !kind.native() {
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
        // Classify only the initial write request. Once displayed, a change
        // between absent and existing must never change the approved operation.
        let kind = if kind.writing() && approved.is_none() {
            match target.symlink_metadata() {
                Ok(m) if m.is_file() => Kind::Write,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Kind::Create,
                _ => return Err(STALE.into()),
            }
        } else {
            kind
        };
        let checked = if kind == Kind::Create {
            if !matches!(target.symlink_metadata(),Err(e) if e.kind()==std::io::ErrorKind::NotFound)
            {
                return Err(STALE.into());
            }
            dir
        } else {
            target
        };
        for part in checked.ancestors() {
            if part.symlink_metadata().map_err(why)?.file_attributes() & 0x400 != 0 {
                return Err("链接目录不能记住授权。".into());
            }
        }
        let absolute = checked.canonicalize().map_err(why)?;
        let actual = absolute
            .to_str()
            .and_then(|p| p.strip_prefix(r"\\?\"))
            .ok_or(STALE)?;
        if !actual.eq_ignore_ascii_case(&checked.to_str().ok_or(STALE)?.replace('/', r"\"))
            || (absolute.starts_with(self.root.canonicalize().map_err(why)?)
                && !(kind == Kind::Command
                    && absolute == self.root.join("buildbox").canonicalize().map_err(why)?))
        {
            return Err("仅支持普通本地目录。".into());
        }
        let address = v.address()?.0;
        let publisher = format!("{source}/{provider}");
        let mut host = self.permission_host(kind)?;
        let prompt = host.scope_for(json!({
            "provider":kind.provider(),"app":app,"address":address,"model":engine,
            "path":path,"program":native.as_ref().map(|info|info.executable.display().to_string()).unwrap_or_default(),
            "server":"","method":""
        }))?;
        let purpose = prompt["purpose"].as_str().ok_or(STALE)?;
        let req = Request {
            principal: SPACE,
            app: &app,
            publisher: &publisher,
            purpose,
            strand: LIST,
            key: "directory",
            directory: dir,
            policy_version: 1,
            generation: 1,
            sensitive: false,
            delegated: false,
            preview: false,
        };
        let last = host.query(STRAND, "browse", json!({"index":-1}))?;
        let total = last["ok"]["total"].as_i64().ok_or(STALE)?;
        let first = total == 0 && approved.is_none();
        let subject = Subject {
            principal: kind.principal(),
            app: &app,
            publisher: &publisher,
            version: &source,
            purpose,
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
        let launch = native.as_ref().map(program::Plan::launch);
        let action = if let Some(ref launch) = launch {
            if kind == Kind::Command {
                Action::Command(launch)
            } else {
                Action::Program(launch)
            }
        } else if kind == Kind::Create {
            Action::CreateFile(&leaf)
        } else if kind == Kind::Write {
            Action::WriteFile(&leaf)
        } else {
            Action::ReadFile(&leaf)
        };
        enum Local {
            Names(DirectoryBook),
            Scoped(Book),
        }
        let temporary;
        let mut book = if kind != Kind::Names {
            Local::Scoped(self.scoped_book(kind, first)?)
        } else {
            Local::Names(self.book(first)?)
        };
        let proof_for = |book: &Local, n| match book {
            Local::Scoped(b) => b.proof(n, &subject, &action),
            Local::Names(b) => b.proof(n, &req),
        };
        let expires = if let Some(pending) = &approved {
            pending.shown["offer"]["expires"].as_i64().ok_or(STALE)?
        } else {
            host.offer_expiry()?
        };
        let offer = match &book {
            Local::Scoped(b) => b.offer(&subject, &action, expires),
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
        let mut tree_choice = None;
        if check_tree {
            let confirmation = approved.as_ref().and_then(|p| p.tree.as_ref());
            if confirmation.is_some()
                && (existing.is_some()
                    || host.approval(&value, None, false)? != approved.as_ref().ok_or(STALE)?.shown)
            {
                return Err(STALE.into());
            }
            if existing.is_none() {
                let q = tree::Request {
                    address: &address,
                    model: &engine,
                    identity: &identity,
                    plan: &plan,
                    kind,
                    subject,
                    path: &path,
                    content: &content,
                    expires,
                };
                match self.tree_access(q, confirmation) {
                    Ok(tree::Decision::Sent) => return Ok(None),
                    Ok(tree::Decision::Preview(page)) if confirmation.is_none() => {
                        tree_choice = Some(page)
                    }
                    Ok(tree::Decision::FileOnly) if confirmation.is_none() => {}
                    _ => {
                        self.studio = None;
                        return Err(
                            "目录授权或操作未确认，本轮已停止。请检查文件和授权记录。".into()
                        );
                    }
                }
            }
        }
        // A one-shot approval is scoped to this operation only. It must recheck
        // the exact same object and never take the ordinary upsert path.
        let serial = if once {
            let pending = approved.as_ref().ok_or(STALE)?;
            host.approval(&value, Some(&pending.shown), true)?;
            if existing.is_some() {
                return Err(STALE.into());
            }
            temporary = tempfile::tempdir().map_err(why)?;
            let one = Book::create(
                &temporary.path().join("once.book"),
                kind.principal(),
                if kind == Kind::Create {
                    Provider::CreateFile
                } else {
                    Provider::WriteFile
                },
            )
            .map_err(why)?;
            let offer = one.offer(&subject, &action, expires).map_err(why)?;
            if offer.value()["evidence"]["binding"] != value["evidence"]["binding"] {
                return Err(STALE.into());
            }
            let n = one.approve(offer, &subject, &action).map_err(why)?;
            book = Local::Scoped(one);
            n
        } else if let Some(n) = existing {
            if approved.is_some() {
                return Err(STALE.into());
            }
            n
        } else {
            let page = host.approval(&value, approved.as_ref().map(|p| &p.shown), false)?;
            if approved.is_none() {
                // No directory handle or exclusive book lock is held while the user reads.
                self.history.ticket = new_ticket()?;
                let token = self.history.ticket.clone();
                self.history.pending = Some(Pending {
                    kind,
                    tree: tree_choice.clone(),
                    token: token.clone(),
                    plan: raw.to_owned(),
                    shown: page.clone(),
                    created: Instant::now(),
                });
                let details=native.as_ref().map(|n|json!({"exe":n.executable,"args":n.args,"folder":n.directory,"command":n.command}));
                return Ok(Some(
                    json!({"ticket":token,"path":path,"page":page,"prompt":prompt,"native":details,"tree":tree_choice}),
                ));
            };
            let serial = value["evidence"]["serial"].as_i64().ok_or(STALE)?;
            if match &mut book {
                Local::Scoped(b) => b.approve(offer, &subject, &action),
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
        if existing.is_none() && !once {
            if host.query(STRAND, "may_request", json!({"proof":proof}))? != true {
                return Err(STALE.into());
            }
            host.save_history()?;
        }
        if let Some(native) = native {
            let Local::Scoped(b) = book else {
                return Err(STALE.into());
            };
            identity["expected"] = plan;
            self.history.running = Some(program::Running::start(
                b,
                host,
                serial,
                proof,
                identity,
                _config_guard,
                &subject,
                native,
            )?);
            self.busy = Some(false);
            return Ok(None);
        }
        if kind.writing() {
            let Local::Scoped(b) = &book else {
                return Err(STALE.into());
            };
            self.claim_write(&identity, &plan)?;
            let outcome = if kind == Kind::Create {
                b.write_file(serial, &subject, &leaf, content.as_bytes())
                    .map(|_| None)
            } else {
                b.write_file_backed_up(serial, &subject, &leaf, content.as_bytes())
                    .map(Some)
            };
            let written = outcome.is_ok()
                && (kind == Kind::Create
                    || proof_for(&book, serial).is_ok_and(|current| current == proof));
            // Exclusive creation changes the binding (the name is no longer
            // vacant). Only the pre-execution proof can record this use.
            let recorded = once
                || (written
                    && host
                        .query(STRAND, "used", json!({"proof":proof}))
                        .is_ok_and(|v| v == true)
                    && host.save_history().is_ok());
            // Kept in the trusted desktop only. Neither backup names nor system
            // errors should be replayed to the model as tool instructions.
            let detail = match outcome {
                Ok(Some(relative)) => format!("原件备份在 {}", dir.join(relative).display()),
                Ok(None) => "新建完成".to_owned(),
                Err(e) => format!("写入未确认，请核对原件和 X-Recovery。{e}"),
            };
            post(
                json!({"event":"writeReceipt","path":path,"confirmed":written && recorded,"detail":detail}),
            );
            identity["expected"] = plan;
            identity["confirmed"] = json!(written && recorded);
            self.studio
                .as_mut()
                .ok_or(STALE)?
                .call(1, "xide.Studio", "writing_result", identity, 600000)
                .map_err(|_| "文件可能已写入，请核对后再操作。")?;
            self.poll = Some(Instant::now());
            self.busy = Some(false);
            return Ok(None);
        }
        let result = match &mut book {
            Local::Scoped(b) => {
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
        identity[if kind == Kind::Read {
            "content"
        } else {
            "names"
        }] = result;
        self.studio.as_mut().ok_or(STALE)?.call(
            1,
            "xide.Studio",
            if kind == Kind::Read {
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
