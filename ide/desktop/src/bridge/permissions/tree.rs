//! Directory text grants are independent from single files and from directory listing.
//! Only the Studio plan supplies the target. The page can return a ticket, never a root.
use super::{
    json, new_ticket, post, why, Action, Kind, Path, Result, Session, Subject, Value, STALE, STRAND,
};
use std::time::Instant;
use x_runtime::consent::Tree;

pub(super) struct Request<'a> {
    pub identity: &'a Value,
    pub plan: &'a Value,
    pub kind: Kind,
    pub subject: Subject<'a>,
    pub requester: &'a str,
    pub path: &'a str,
    pub content: &'a str,
    pub expires: i64,
}
pub(super) enum Decision {
    FileOnly,
    Preview(Value),
    Sent,
}

impl Session {
    fn relative_to(&mut self, q: &Request<'_>, root: &str) -> Result<Option<(String, String)>> {
        let mut input = q.identity.clone();
        input["root"] = json!(root);
        input["expected"] = q.plan.clone();
        let reply = self
            .studio
            .as_mut()
            .ok_or(STALE)?
            .query("xide.Studio", "tree_plan", input)?;
        if reply.is_null() {
            return Ok(None);
        }
        let [direction, base, relative]: [String; 3] =
            serde_json::from_str(reply.as_str().ok_or(STALE)?).map_err(why)?;
        if direction != if q.kind.writing() { "write" } else { "read" }
            || (!root.is_empty() && base != root)
            || format!("{base}/{relative}") != q.path
            || (root.is_empty() && relative.contains('/'))
        {
            return Err(STALE.into());
        }
        Ok(Some((base, relative)))
    }

    pub(super) fn tree_access(
        &mut self,
        q: Request<'_>,
        confirmed: Option<&Value>,
    ) -> Result<Decision> {
        let Some((parent, _)) = self.relative_to(&q, "")? else {
            return Ok(Decision::FileOnly);
        };
        let kind = if q.kind.writing() {
            Kind::WriteTree
        } else {
            Kind::ReadTree
        };
        let mut host = self.permission_host(kind)?;
        let last = host.query(STRAND, "browse", json!({"index":-1}))?;
        let count = last["ok"]["total"]
            .as_i64()
            .filter(|n| (0..=128).contains(n))
            .ok_or(STALE)?;
        let book = self.scoped_book(kind, count == 0 && confirmed.is_none())?;
        // Do not derive authority from a stored display string. It only selects
        // candidate roots; the provider must prove the binding against the live root.
        let prefix = if q.kind.writing() {
            "新建或备份改写目录文本 · "
        } else {
            "读取目录文本 · "
        };
        let prefix = format!("{} · {prefix}", q.requester);
        let mut selected = None;
        for index in (0..count).rev() {
            let record = host.query(STRAND, "history", json!({"index":index}))?;
            let approval = &record["approval"];
            let b = &approval["binding"];
            if b["scope"]["app"] != q.subject.app || b["scope"]["publisher"] != q.subject.publisher
            {
                continue;
            }
            let Some(root) = b["purpose"]
                .as_str()
                .and_then(|p| p.strip_prefix(prefix.as_str()))
            else {
                continue;
            };
            if q.path
                .strip_prefix(root)
                .is_some_and(|s| s.starts_with('/'))
            {
                selected = Some((
                    root.to_owned(),
                    approval["serial"].as_i64().ok_or(STALE)?,
                    b.clone(),
                ));
                break;
            }
        }
        // Never widen a new request to a previously approved ancestor.
        let mut roots = Vec::new();
        if let Some((root, n, binding)) = selected {
            roots.push((root, Some((n, binding))))
        }
        roots.push((parent, None));
        for (root, previous) in roots {
            let (_, relative) = self.relative_to(&q, &root)?.ok_or(STALE)?;
            let directory = Path::new(&root);
            let absolute = directory.canonicalize().map_err(why)?;
            if self
                .root
                .canonicalize()
                .map_err(why)?
                .starts_with(&absolute)
                || directory.parent().is_none()
                || directory.parent().is_some_and(|p| p.as_os_str().is_empty())
            {
                return Ok(Decision::FileOnly);
            }
            let purpose = format!("{prefix}{root}");
            let subject = Subject {
                principal: kind.principal(),
                purpose: &purpose,
                ..q.subject
            };
            let tree = Tree {
                directory,
                project: q.subject.app,
                max_bytes: 65536,
            };
            let action = if q.kind.writing() {
                Action::WriteTree(&tree)
            } else {
                Action::ReadTree(&tree)
            };
            let serial = if let Some((n, binding)) = previous {
                if book.binding(&subject, &action).map_err(why)? != binding {
                    continue;
                }
                let Ok(proof) = book.proof(n, &subject, &action) else {
                    continue;
                };
                if host.query(STRAND, "latest", json!({"binding":binding}))? != n
                    || host.query(STRAND, "may_request", json!({"proof":proof}))? != true
                {
                    continue;
                }
                if confirmed.is_some() {
                    return Err(STALE.into());
                }
                n
            } else {
                if count == 128 {
                    return Ok(Decision::FileOnly);
                }
                let Ok(offer) = book.offer(&subject, &action, q.expires) else {
                    return Ok(Decision::FileOnly);
                };
                let value = offer.value();
                if value["evidence"]["serial"] != count + 1 {
                    return Err(STALE.into());
                }
                let operation = if confirmed.is_some() {
                    "present"
                } else {
                    "preview"
                };
                let response = host.query(STRAND, operation, json!({"offer":value}))?;
                let page = response.get("ok").ok_or(STALE)?;
                let Some(expected) = confirmed else {
                    return Ok(Decision::Preview(
                        json!({"ticket":new_ticket()?,"page":page,"root":root,"write":q.kind.writing()}),
                    ));
                };
                if expected["page"] != *page || expected["root"] != root {
                    return Err(STALE.into());
                }
                let saved =
                    host.query(STRAND, "decide", json!({"expected":page,"remember":true}))?;
                let n = saved["ok"].as_i64().ok_or(STALE)?;
                host.save_history()?;
                if book.approve(offer, &subject, &action).map_err(why)? != n {
                    return Err(STALE.into());
                }
                n
            };
            let proof = book.proof(serial, &subject, &action).map_err(why)?;
            if host.query(STRAND, "may_request", json!({"proof":proof}))? != true {
                return Err(STALE.into());
            }
            host.save_history()?;
            let mut args = q.identity.clone();
            args["expected"] = q.plan.clone();
            let record = |host: &mut super::Host| -> Result<()> {
                if book.proof(serial, &subject, &action).map_err(why)? != proof
                    || host.query(STRAND, "used", json!({"proof":proof}))? != true
                {
                    return Err(STALE.into());
                }
                host.save_history()
            };
            let tool = if q.kind.writing() {
                self.claim_write(q.identity, q.plan, true)?;
                let outcome = if q.kind == Kind::Create {
                    book.create_tree_file(serial, &subject, &tree, &relative, q.content.as_bytes())
                        .map(|_| "新建完成".to_string())
                } else {
                    book.write_tree_backed_up(
                        serial,
                        &subject,
                        &tree,
                        &relative,
                        q.content.as_bytes(),
                    )
                    .map(|p| format!("原件备份在 {}", directory.join(p).display()))
                };
                let done = outcome.is_ok() && record(&mut host).is_ok();
                let detail = outcome.unwrap_or_else(|_| {
                    "写入未确认，请核对文件和 X-Recovery，不要自动重试。".into()
                });
                post(
                    json!({"event":"writeReceipt","path":q.path,"detail":detail,"confirmed":done}),
                );
                args["confirmed"] = json!(done);
                "writing_result"
            } else {
                let bytes = book
                    .read_tree(serial, &subject, &tree, &relative)
                    .map_err(|_| "目录读取未确认，请检查文件与大小。")?;
                let text = String::from_utf8(bytes).map_err(|_| "只允许 UTF-8 文本。")?;
                if text.contains('\0') {
                    return Err(STALE.into());
                }
                record(&mut host)?;
                args["content"] = json!(text);
                "reading_result"
            };
            self.studio
                .as_mut()
                .ok_or(STALE)?
                .call(1, "xide.Studio", tool, args, 600000)?;
            self.busy = Some(false);
            self.poll = Some(Instant::now());
            return Ok(Decision::Sent);
        }
        Err(STALE.into())
    }
}
