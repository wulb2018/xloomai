//! Only the trusted desktop may inspect this profile's local approval history.
//! Paths come from a pending Studio action. The page only returns an opaque ticket.
mod connector;
mod program;
mod tree;
use super::{json, place, post, why, Host, Result, Session, Value};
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

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Category {
    kind: Kind,
    title: String,
}

// The page sees only the category. Paths and identities stay between the
// trusted policy images and this adapter.
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Source {
    category: Category,
    provider: String,
    principal: String,
    history: String,
    book: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProviderAccess {
    create: bool,
    total: i64,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum BookUse {
    Propose,
    Confirm,
    Withdraw,
}
impl BookUse {
    fn request(confirmation: bool) -> Self {
        if confirmation {
            Self::Confirm
        } else {
            Self::Propose
        }
    }
}

enum Local {
    Names(DirectoryBook),
    Scoped(Book),
}

pub(super) struct History {
    sources: [Source; 9],
    connector: Option<connector::Job>,
    running: Option<program::Running>,
    ticket: String,
    pending: Option<Pending>,
    visible: Option<(Kind, i64, Value)>,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum DirectStep {
    Reuse { serial: i64 },
    InspectTree,
    Display { page: Value },
    Temporary { page: Value },
    Register { page: Value },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WriteReceipt {
    confirmed: bool,
    detail: String,
}

struct WriteResult<'a> {
    path: &'a str,
    kind: Kind,
    provider: &'a str,
    directory: &'a Path,
    once: bool,
    verified: bool,
    outcome: std::io::Result<Option<std::path::PathBuf>>,
}

impl Host {
    fn direct_step(
        &mut self,
        offer: &Value,
        prior: Option<&Value>,
        expected: Option<&Value>,
        stage: Stage,
        tree: bool,
    ) -> Result<DirectStep> {
        let reply = self.query(
            STRAND,
            "direct_step",
            json!({"offer":offer,"prior":prior,"expected":expected,"stage":stage,"tree":tree}),
        )?;
        let step = super::checked_reply::<DirectStep>(reply).map_err(|_| stale_message())?;
        // Validate the adapter action against the original, trusted input. The
        // policy cannot silently switch from one scope or lifetime to another.
        let matches = match &step {
            DirectStep::Reuse { serial } => {
                stage == Stage::Initial
                    && prior.is_some_and(|proof| {
                        proof["serial"] == *serial
                            && proof["binding"] == offer["evidence"]["binding"]
                    })
            }
            DirectStep::InspectTree => {
                tree && match stage {
                    Stage::Initial => expected.is_none(),
                    Stage::Directory => expected.is_some_and(|p| p["offer"] == *offer),
                    _ => false,
                }
            }
            DirectStep::Display { page } => {
                stage == Stage::Initial && !tree && page["offer"] == *offer
            }
            DirectStep::Temporary { page } => {
                stage == Stage::Single && expected == Some(page) && page["offer"] == *offer
            }
            DirectStep::Register { page } => {
                stage == Stage::Exact && expected == Some(page) && page["offer"] == *offer
            }
        };
        if !matches {
            return Err(stale_message().into());
        }
        if prior.is_some() || matches!(step, DirectStep::Register { .. }) {
            self.save_history()?;
        }
        Ok(step)
    }

    // After a write the Studio must receive a result even if recording the
    // use, persisting the history or obtaining the local receipt fails.
    fn finish_write(&mut self, result: WriteResult<'_>, proof: &Value) -> bool {
        let WriteResult {
            path,
            kind,
            provider,
            directory,
            once,
            verified,
            outcome,
        } = result;
        let verified = verified && outcome.is_ok();
        let recorded = !once
            && verified
            && self
                .query(STRAND, "used", json!({"proof":proof}))
                .is_ok_and(|v| v == true)
            && self.save_history().is_ok();
        let (backup, fault) = match outcome {
            Ok(relative) => (
                relative.map(|p| directory.join(p).display().to_string()),
                None,
            ),
            Err(e) => (None, Some(e.to_string())),
        };
        let args = json!({
            "kind":kind, "provider":provider, "once":once, "verified":verified,
            "recorded":recorded, "backup":backup, "fault":fault
        });
        let receipt = self
            .query(STRAND, "write_receipt", args)
            .ok()
            .and_then(|value| serde_json::from_value::<WriteReceipt>(value).ok())
            .filter(|r| {
                let observed =
                    verified && (once || recorded) && (backup.is_some() == (kind == Kind::Write));
                !r.detail.trim().is_empty() && (!r.confirmed || observed)
            })
            .unwrap_or_else(|| WriteReceipt {
                confirmed: false,
                detail: x_ide_text::t!("写入未确认，请核对文件和 X-Recovery，不要自动重试。").into(),
            });
        post(
            json!({"event":"writeReceipt","path":path,"confirmed":receipt.confirmed,"detail":receipt.detail}),
        );
        receipt.confirmed
    }

    fn offer_expiry(&mut self) -> Result<i64> {
        self.query(STRAND, "offer_expiry", json!({}))?
            .as_i64()
            .ok_or_else(|| x_ide_text::t!("无法核对授权期限，请检查系统时间。").into())
    }

    // The original page is kept by the trusted host. Never build it from a click.
    fn approval(&mut self, offer: &Value, expected: Option<&Value>) -> Result<Value> {
        let mut reply = self.query(
            STRAND,
            "authorize",
            json!({"offer":offer,"expected":expected,"once":false}),
        )?;
        let page = reply.get_mut("ok").ok_or(stale_message())?.take();
        if page["offer"] != *offer || expected.is_some_and(|seen| *seen != page) {
            return Err(stale_message().into());
        }
        if expected.is_some() {
            self.save_history()?;
        }
        Ok(page)
    }

    fn scope_for(&mut self, info: Value) -> Result<Value> {
        let mut reply = self.query(STRAND, "scope_for", info)?;
        reply
            .get_mut("ok")
            .map(Value::take)
            .ok_or_else(|| stale_message().into())
    }

    fn save_history(&mut self) -> Result<()> {
        self.save()
    }
}

impl Session {
    pub(super) fn history_available(&self) -> bool {
        self._bundle.is_none()
            && !self.bin.join("release.json").exists()
            && crate::language::image(&self.bin, IMAGE).is_file()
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
            return Err(x_ide_text::t!("当前无法查看本地授权记录。").into());
        }
        let stale = x_ide_text::t!("授权记录已变化，请重新查看。");
        let action = request["action"].as_str().unwrap_or("");
        // Old windows may omit the category. A malformed value must never
        // redirect a withdrawal to the default book.
        let kind = match request.get("kind") {
            None => self.history.sources[0].category.kind,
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
        let source = self.history.source(kind)?;
        let mut host = self.permission_host(source)?;
        let mut reply = host.query(
            STRAND,
            "navigate",
            json!({
                "action":action,"index":index,"seen":seen,
                "provider":source.provider,"principal":source.principal
            }),
        )?;
        let step = reply.get_mut("ok").ok_or(stale)?;
        let mut page = step["page"].take();
        if step["withdraw"] == true {
            let uncertain = x_ide_text::t!("本地撤销结果未确认，请重新查看并核对提供方。");
            let expected = seen.as_ref().ok_or(stale)?;
            if action != "withdraw" || page["record_seen"] != *expected || page["index"] != index {
                return Err(stale.into());
            }
            let scope = &expected["approval"]["binding"]["scope"];
            if scope["provider"] == source.provider && scope["principal"] == source.principal {
                let serial = expected["approval"]["serial"].as_i64().ok_or(stale)?;
                if step["provider_serial"] != serial {
                    return Err(stale.into());
                }
                match self.open_provider(source, &mut host, BookUse::Withdraw)?.0 {
                    Local::Scoped(book) => {
                        book.withdraw(serial).map_err(|_| uncertain)?;
                        if !book.drain(serial, WAIT).map_err(|_| uncertain)? {
                            return Err(uncertain.into());
                        }
                    }
                    Local::Names(mut book) => book.withdraw(serial).map_err(|_| uncertain)?,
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
    // A profile may only select the matching native capability. These
    // closed identifiers are also the only admissible local path stems.
    fn adapter(self) -> (&'static str, Option<Provider>) {
        match self {
            Self::Names => ("directory", None),
            Self::Connector => ("connector", Some(Provider::Connector)),
            Self::Program => ("program", Some(Provider::Program)),
            Self::Command => ("command", Some(Provider::Command)),
            Self::ReadTree => ("tree-read", Some(Provider::ReadTree)),
            Self::WriteTree => ("tree-write", Some(Provider::WriteTree)),
            Self::Read => ("read", Some(Provider::ReadFile)),
            Self::Create => ("create", Some(Provider::CreateFile)),
            Self::Write => ("write", Some(Provider::WriteFile)),
        }
    }
}

impl Source {
    fn matches_adapter(&self) -> bool {
        let kind = self.category.kind;
        let (key, adapter) = kind.adapter();
        if self.book != format!("{key}.book") {
            return false;
        }
        if adapter.is_none() {
            return self.history == "permissions"
                && self.principal == "xstudio-local"
                && self.provider == "local-directory-v1";
        }
        let provider = match kind {
            Kind::Connector => "connector-tool-v1".to_owned(),
            Kind::Read | Kind::Write | Kind::Create => format!("local-{key}-file-v1"),
            _ => format!("local-{key}-v1"),
        };
        self.history == format!("{key}-permissions")
            && self.principal == format!("xstudio-{key}")
            && self.provider == provider
    }
}

fn stale_message() -> &'static str { x_ide_text::t!("目标、项目、模型或审批已变化。请重新申请。") }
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
        let sources: [Source; 9] =
            serde_json::from_value(settings.settings("approval_sources", json!({}))?)
                .map_err(why)?;
        if sources[0].category.kind != Kind::Names {
            return Err(x_ide_text::t!("本地授权默认分类无效。").into());
        }
        for (i, source) in sources.iter().enumerate() {
            let item = &source.category;
            if !source.matches_adapter()
                || item.title.trim().is_empty()
                || item.title.len() > 128
                || item.title.contains(char::is_control)
                || sources[..i]
                    .iter()
                    .any(|old| old.category.kind == item.kind || old.category.title == item.title)
            {
                return Err(x_ide_text::t!("本地授权分类或提供方无效。").into());
            }
        }
        Ok(Self {
            sources,
            connector: None,
            running: None,
            ticket: String::new(),
            pending: None,
            visible: None,
        })
    }

    pub(super) fn categories(&self) -> Value {
        json!(self.sources.each_ref().map(|s| &s.category))
    }

    fn source(&self, kind: Kind) -> Result<&Source> {
        self.sources
            .iter()
            .find(|s| s.category.kind == kind)
            .ok_or_else(|| stale_message().to_owned())
    }

    pub(super) fn write_pending(&self) -> bool {
        self.pending.as_ref().is_some_and(|p| p.kind.writing())
    }
    pub(super) fn clear_offer(&mut self) {
        self.pending = None;
    }
}

impl Session {
    fn permission_host(&self, source: &Source) -> Result<Host> {
        let dir = self.root.join(&source.history);
        Host::start(
            &self.bin,
            &[
                "--state".into(),
                dir.to_str().ok_or(x_ide_text::t!("授权目录路径无法表示"))?.into(),
                super::path_text(&crate::language::image(&self.bin, IMAGE))?.into(),
            ],
        )
        .map_err(|_| x_ide_text::t!("授权记录被占用或无法读取，请稍后重试。").into())
    }

    // Keep the history host alive while checking the private provider file.
    // Creation is exclusive, and recovery never falls back to creation.
    fn open_provider(
        &self,
        source: &Source,
        host: &mut Host,
        purpose: BookUse,
    ) -> Result<(Local, i64)> {
        let path = self.root.join(&source.book);
        let exists = match path.symlink_metadata() {
            Ok(m) if m.is_file() && m.file_attributes() & 0x400 == 0 => true,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => false,
            _ => return Err(x_ide_text::t!("授权账本无法核对，请检查原件。").into()),
        };
        let access: ProviderAccess = super::checked_reply(host.query(
            STRAND,
            "provider_access",
            json!({
                "provider": source.provider,
                "principal": source.principal,
                "purpose": purpose,
                "exists": exists
            }),
        )?)?;
        if !(0..=128).contains(&access.total)
            || access.create == exists
            || (access.create && (purpose != BookUse::Propose || access.total != 0))
        {
            return Err(stale_message().into());
        }
        let principal = &source.principal;
        let book = match source.category.kind.adapter().1 {
            None => {
                let book = if access.create {
                    DirectoryBook::create(&path, principal)
                } else {
                    DirectoryBook::recover(&path, principal)
                };
                Local::Names(book.map_err(|_| x_ide_text::t!("目录提供方记录不可用，请检查原件或稍后重试。"))?)
            }
            Some(provider) => {
                let book = if access.create {
                    Book::create(&path, principal, provider)
                } else {
                    Book::recover(&path, principal, provider)
                };
                Local::Scoped(book.map_err(|_| x_ide_text::t!("提供方记录不可用，请检查原件或稍后重试。"))?)
            }
        };
        Ok((book, access.total))
    }

    fn scoped_book(
        &self,
        source: &Source,
        host: &mut Host,
        purpose: BookUse,
    ) -> Result<(Book, i64)> {
        match self.open_provider(source, host, purpose)? {
            (Local::Scoped(book), total) => Ok((book, total)),
            _ => Err(stale_message().into()),
        }
    }

    pub(super) fn listing_review(&mut self, message: &Value) -> Result<bool> {
        if !self.history_available() || !crate::language::image(&self.bin, "xide.Listing.xs").is_file() {
            return Ok(false);
        }
        self.history.clear_offer();
        let entry =
            self.studio
                .as_mut()
                .ok_or(stale_message())?
                .query("xide.Studio", "approval_kind", json!({}))?;
        let kind = match entry.as_str() {
            Some("connector") => Kind::Connector,
            Some("program") => Kind::Program,
            Some("command") => Kind::Command,
            Some("read") => Kind::Read,
            Some("change") => Kind::Create,
            Some("names") => Kind::Names,
            Some("") => return Ok(false),
            _ => return Err(stale_message().into()),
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
                    json!({"event":"answer","text":x_ide_text::t!("无法核对写入请求。{1}\n请核对文件并输入 /取消 结束本轮。", e),"review":false}),
                );
            }
            Err(e) => {
                post(
                    json!({"event":"answer","text":x_ide_text::t!("{1}\n仅可单次确认。{2}", message.as_str().unwrap_or(""), e),"review":true}),
                );
            }
        }
        Ok(true)
    }

    pub(super) fn answer_listing(&mut self, request: &Value, once: bool) -> Result<()> {
        let pending = self.history.pending.take().ok_or(stale_message())?;
        let ticket = request["ticket"].as_str().ok_or(stale_message())?;
        let exact = ticket == pending.token;
        let directory = pending.tree.as_ref().and_then(|v| v["ticket"].as_str()) == Some(ticket);
        let elapsed = pending.created.elapsed();
        if elapsed > Duration::from_secs(300) || !self.history_available() {
            return Err(stale_message().into());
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
        let stage: Stage = serde_json::from_value(reply).map_err(|_| stale_message())?;
        match stage {
            Stage::Exact if exact && !directory && !once => {}
            Stage::Directory if directory && !exact && !once => {}
            Stage::Single if exact && !directory && once && pending.kind.writing() => {}
            _ => return Err(stale_message().into()),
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
            .ok_or(stale_message())?
            .query("xide.Studio", "claim_write", args)?
            != true
        {
            return Err(stale_message().into());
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
            return Err(x_ide_text::t!("请先选定模型。").into());
        }
        let profile = self.profile_identity()?;
        let mut identity = json!({"link":bound.link,"model":bound.policy.model,"profile":profile});
        let mut args = identity.clone();
        args["kind"] = json!(kind);
        args["stage"] = json!(stage);
        let reply =
            self.studio
                .as_mut()
                .ok_or(stale_message())?
                .query("xide.Studio", "desktop_approval", args)?;
        let (plan, check_tree) = match super::checked_reply::<DesktopApproval>(reply)? {
            DesktopApproval::Ordinary if approved.is_none() => return Ok(Some(Value::Null)),
            DesktopApproval::Scoped { plan, tree } => (Value::String(plan), tree),
            _ => return Err(stale_message().into()),
        };
        // A scope must never be widened, narrowed or reclassified by a reply.
        let once = stage == Stage::Single;
        let raw = plan.as_str().ok_or(stale_message())?;
        if approved.as_ref().is_some_and(|p| p.plan != raw)
            || (check_tree && !(kind.writing() || kind == Kind::Read))
            || (approved.is_some() && check_tree != (stage == Stage::Directory))
        {
            return Err(stale_message().into());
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
            target.parent().ok_or(stale_message())?
        } else {
            target
        };
        if !dir.is_absolute()
            || !dir.is_dir()
            || path.chars().any(|c| {
                c.is_control() || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
            })
        {
            return Err(stale_message().into());
        }
        // Do not persist access through a junction, short alias or the profile itself.
        // Classify only the initial write request. Once displayed, a change
        // between absent and existing must never change the approved operation.
        let kind = if kind.writing() && approved.is_none() {
            match target.symlink_metadata() {
                Ok(m) if m.is_file() => Kind::Write,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Kind::Create,
                _ => return Err(stale_message().into()),
            }
        } else {
            kind
        };
        let checked = if kind == Kind::Create {
            if !matches!(target.symlink_metadata(),Err(e) if e.kind()==std::io::ErrorKind::NotFound)
            {
                return Err(stale_message().into());
            }
            dir
        } else {
            target
        };
        for part in checked.ancestors() {
            if part.symlink_metadata().map_err(why)?.file_attributes() & 0x400 != 0 {
                return Err(x_ide_text::t!("链接目录不能记住授权。").into());
            }
        }
        let absolute = checked.canonicalize().map_err(why)?;
        let actual = absolute
            .to_str()
            .and_then(|p| p.strip_prefix(r"\\?\"))
            .ok_or(stale_message())?;
        if !actual.eq_ignore_ascii_case(&checked.to_str().ok_or(stale_message())?.replace('/', r"\"))
            // A delivered program keeps its session below the folder of the desk.
            || (absolute.starts_with(place::here().home().canonicalize().map_err(why)?)
                && !(kind == Kind::Command
                    && absolute == self.root.join("buildbox").canonicalize().map_err(why)?))
        {
            return Err(x_ide_text::t!("仅支持普通本地目录。").into());
        }
        let address = v.address()?.0;
        let publisher = format!("{source}/{provider}");
        let binding = self.history.source(kind)?.clone();
        let mut host = self.permission_host(&binding)?;
        let prompt = host.scope_for(json!({
            "provider":binding.provider,"app":app,"address":address,"model":engine,
            "path":path,"program":native.as_ref().map(|info|info.executable.display().to_string()).unwrap_or_default(),
            "server":"","method":""
        }))?;
        let purpose = prompt["purpose"].as_str().ok_or(stale_message())?;
        let req = Request {
            principal: &binding.principal,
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
        let (mut book, total) =
            self.open_provider(&binding, &mut host, BookUse::request(approved.is_some()))?;
        let subject = Subject {
            principal: &binding.principal,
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
            name: target.file_name().and_then(|s| s.to_str()).ok_or(stale_message())?,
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
        let temporary;
        let proof_for = |book: &Local, n| match book {
            Local::Scoped(b) => b.proof(n, &subject, &action),
            Local::Names(b) => b.proof(n, &req),
        };
        let expires = if let Some(pending) = &approved {
            pending.shown["offer"]["expires"].as_i64().ok_or(stale_message())?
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
            return Err(x_ide_text::t!("审批双方记录不一致，请核对。").into());
        }
        let previous = host.query(
            STRAND,
            "latest",
            json!({"binding":value["evidence"]["binding"]}),
        )?;
        let prior = previous.as_i64().and_then(|n| proof_for(&book, n).ok());
        let expected = approved.as_ref().map(|p| &p.shown);
        let mut step = host.direct_step(&value, prior.as_ref(), expected, stage, check_tree)?;
        let mut tree_choice = None;
        if matches!(step, DirectStep::InspectTree) {
            let confirmation = approved.as_ref().and_then(|p| p.tree.as_ref());
            if confirmation.is_some() != (stage == Stage::Directory) {
                return Err(stale_message().into());
            }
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
                    return Err(x_ide_text::t!("目录授权或操作未确认，本轮已停止。请检查文件和授权记录。").into());
                }
            }
            // Only an unconfirmed request can return here. Ask about the
            // identical file, without looking up the directory a second time.
            step = host.direct_step(&value, None, None, Stage::Initial, false)?;
        }
        let newly_granted = matches!(step, DirectStep::Register { .. });
        let serial = match step {
            DirectStep::InspectTree => return Err(stale_message().into()),
            DirectStep::Reuse { serial } => serial,
            DirectStep::Temporary { .. } => {
                temporary = tempfile::tempdir().map_err(why)?;
                let one = Book::create(
                    &temporary.path().join("once.book"),
                    &binding.principal,
                    if kind == Kind::Create {
                        Provider::CreateFile
                    } else {
                        Provider::WriteFile
                    },
                )
                .map_err(why)?;
                let offer = one.offer(&subject, &action, expires).map_err(why)?;
                if offer.value()["evidence"]["binding"] != value["evidence"]["binding"] {
                    return Err(stale_message().into());
                }
                let n = one.approve(offer, &subject, &action).map_err(why)?;
                book = Local::Scoped(one);
                n
            }
            DirectStep::Display { page } => {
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
            }
            DirectStep::Register { .. } => {
                let serial = value["evidence"]["serial"].as_i64().ok_or(stale_message())?;
                if match &mut book {
                    Local::Scoped(b) => b.approve(offer, &subject, &action),
                    Local::Names(b) => b.approve(offer, &req),
                }
                .map_err(why)?
                    != serial
                {
                    return Err(stale_message().into());
                }
                serial
            }
        };
        let proof = proof_for(&book, serial).map_err(why)?;
        if newly_granted {
            if host.query(STRAND, "may_request", json!({"proof":proof}))? != true {
                return Err(stale_message().into());
            }
            host.save_history()?;
        }
        if let Some(native) = native {
            let Local::Scoped(b) = book else {
                return Err(stale_message().into());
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
                return Err(stale_message().into());
            };
            self.claim_write(&identity, &plan)?;
            let outcome = if kind == Kind::Create {
                b.write_file(serial, &subject, &leaf, content.as_bytes())
                    .map(|_| None)
            } else {
                b.write_file_backed_up(serial, &subject, &leaf, content.as_bytes())
                    .map(Some)
            };
            // Exclusive creation consumes the vacant name. Use the original
            // proof for it, but verify the same object again after an update.
            let verified = kind == Kind::Create
                || (outcome.is_ok()
                    && proof_for(&book, serial).is_ok_and(|current| current == proof));
            let confirmed = host.finish_write(
                WriteResult {
                    path: &path,
                    kind,
                    provider: &binding.provider,
                    directory: dir,
                    once,
                    verified,
                    outcome,
                },
                &proof,
            );
            identity["expected"] = plan;
            identity["confirmed"] = json!(confirmed);
            self.studio
                .as_mut()
                .ok_or(stale_message())?
                .turn("writing_result", identity, 600000)
                .map_err(|_| x_ide_text::t!("文件可能已写入，请核对后再操作。"))?;
            self.poll = Some(Instant::now());
            self.busy = Some(false);
            return Ok(None);
        }
        let result = match &mut book {
            Local::Scoped(b) => {
                let bytes = b
                    .read_file(serial, &subject, &leaf)
                    .map_err(|_| x_ide_text::t!("无法读取该文件或超过 64 KiB。"))?;
                let content = String::from_utf8(bytes).map_err(|_| x_ide_text::t!("仅允许 UTF-8 文本。"))?;
                if content.contains('\0') {
                    return Err(x_ide_text::t!("不允许二进制数据。").into());
                }
                json!(content)
            }
            Local::Names(book) => {
                let rt = Runtime::new()?;
                book.with_directory(serial, &req, &rt, WAIT, || {
                    let strand = rt.weave(&crate::language::image(&self.bin, "xide.Listing.xs"))?;
                    if !rt.run_until(WAIT, |r| !r.has_pending())
                        || rt.strand_name(strand).as_deref() != Some(LIST)
                    {
                        return Err(stale_message().into());
                    }
                    let Response::Value(mut response) =
                        Tools::bind(&rt, strand)?.call_within("names", "{}", None, Some(WAIT))?
                    else {
                        return Err(stale_message().into());
                    };
                    response
                        .get_mut("ok")
                        .map(Value::take)
                        .ok_or_else(|| x_ide_text::t!("无法列出目录。").into())
                })?
            }
        };
        if proof_for(&book, serial).map_err(why)? != proof
            || host.query(STRAND, "used", json!({"proof":proof}))? != true
        {
            return Err(stale_message().into());
        }
        host.save_history()?;
        identity["expected"] = plan;
        identity[if kind == Kind::Read {
            "content"
        } else {
            "names"
        }] = result;
        self.studio.as_mut().ok_or(stale_message())?.turn(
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
