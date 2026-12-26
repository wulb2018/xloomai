//! Only the trusted desktop may inspect this profile's local approval history.
//! No generic strand invocation, caller-supplied paths, serials or grants.
use super::{json, post, Host, Result, Session, Value};

const STRAND: &str = "recovery.Permissions";
const IMAGE: &str = "recovery.Permissions.xs";

#[derive(Default)]
pub(super) struct History {
    ticket: u64,
    visible: Option<(i64, Value)>,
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
        let (index, expected) = if action == "open" {
            (-1, None)
        } else {
            if request["ticket"].as_str() != Some(old.as_str()) {
                return Err(stale.into());
            }
            let (index, seen) = visible.ok_or(stale)?;
            match action {
                "older" if index > 0 => (index - 1, None),
                "newer" => (index + 1, None),
                "withdraw" => (index, Some(seen)),
                _ => return Err(stale.into()),
            }
        };
        let dir = self.root.join("permissions");
        let mut host = Host::start(
            &self.bin,
            &[
                "--state".into(),
                dir.to_str().ok_or("授权目录路径无法表示")?.into(),
                IMAGE.into(),
            ],
        )
        .map_err(|_| "授权记录被占用或无法读取，请稍后重试。")?;
        if let Some(seen) = expected {
            let uncertain = "本地撤销结果未确认，请重新查看并核对提供方。";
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
                page["index"].as_i64().ok_or(stale)?,
                page["record_seen"].clone(),
            ));
        }
        Ok(page.take())
    }
}
