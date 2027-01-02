//! Directory text grants are independent from single files and from directory listing.
//! Only the Studio plan supplies the target. The page can return a ticket, never a root.
use super::{
    json, new_ticket, why, Action, Kind, Path, Result, Session, Subject, Value, WriteResult, stale_message,
    STRAND,
};
use std::time::Instant;
use x_runtime::consent::Tree;

pub(super) struct Request<'a> {
    pub identity: &'a Value,
    pub plan: &'a Value,
    pub kind: Kind,
    pub subject: Subject<'a>,
    pub address: &'a str,
    pub model: &'a str,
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
            .ok_or(stale_message())?
            .query("xide.Studio", "tree_plan", input)?;
        if reply.is_null() {
            return Ok(None);
        }
        let [direction, base, relative]: [String; 3] =
            serde_json::from_str(reply.as_str().ok_or(stale_message())?).map_err(why)?;
        if direction != if q.kind.writing() { "write" } else { "read" }
            || (!root.is_empty() && base != root)
            || format!("{base}/{relative}") != q.path
            || (root.is_empty() && relative.contains('/'))
        {
            return Err(stale_message().into());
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
        let binding = self.history.source(kind)?.clone();
        let mut host = self.permission_host(&binding)?;
        let (book, count) = self.scoped_book(
            &binding,
            &mut host,
            super::BookUse::request(confirmed.is_some()),
        )?;
        // X chooses a prior scope. Both providers must prove the actual root again.
        let prompt = host.scope_for(json!({
            "provider":binding.provider,"app":q.subject.app,"address":q.address,"model":q.model,
            "path":parent,"program":"","server":"","method":""
        }))?;
        let prefix = prompt["prefix"].as_str().ok_or(stale_message())?;
        let prior = host.query(
            STRAND,
            "prior_candidate",
            json!({
                "app":q.subject.app,"publisher":q.subject.publisher,
                "prefix":prefix,"path":q.path,"before":count
            }),
        )?;
        let mut roots = Vec::new();
        if !prior.is_null() {
            let old = &prior["approval"];
            roots.push((
                prior["value"].as_str().ok_or(stale_message())?.to_owned(),
                Some((old["serial"].as_i64().ok_or(stale_message())?, old["binding"].clone())),
            ));
        }
        roots.push((parent, None));
        for (root, previous) in roots {
            let (_, relative) = self.relative_to(&q, &root)?.ok_or(stale_message())?;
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
                principal: &binding.principal,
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
                    return Err(stale_message().into());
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
                    return Err(stale_message().into());
                }
                if confirmed.is_some_and(|item| item["root"] != root) {
                    return Err(stale_message().into());
                }
                let page = host.approval(&value, confirmed.map(|item| &item["page"]))?;
                if confirmed.is_none() {
                    return Ok(Decision::Preview(
                        json!({"ticket":new_ticket()?,"page":page,"root":root,"write":q.kind.writing(),"prompt":prompt}),
                    ));
                }
                let n = value["evidence"]["serial"].as_i64().ok_or(stale_message())?;
                if book.approve(offer, &subject, &action).map_err(why)? != n {
                    return Err(stale_message().into());
                }
                n
            };
            let proof = book.proof(serial, &subject, &action).map_err(why)?;
            if host.query(STRAND, "may_request", json!({"proof":proof}))? != true {
                return Err(stale_message().into());
            }
            host.save_history()?;
            let mut args = q.identity.clone();
            args["expected"] = q.plan.clone();
            let tool = if q.kind.writing() {
                self.claim_write(q.identity, q.plan)?;
                let outcome = if q.kind == Kind::Create {
                    book.create_tree_file(serial, &subject, &tree, &relative, q.content.as_bytes())
                        .map(|_| None)
                } else {
                    book.write_tree_backed_up(
                        serial,
                        &subject,
                        &tree,
                        &relative,
                        q.content.as_bytes(),
                    )
                    .map(Some)
                };
                let verified = outcome.is_ok()
                    && book
                        .proof(serial, &subject, &action)
                        .is_ok_and(|current| current == proof);
                args["confirmed"] = json!(host.finish_write(
                    WriteResult {
                        path: q.path,
                        kind: q.kind,
                        provider: &binding.provider,
                        directory,
                        once: false,
                        verified,
                        outcome,
                    },
                    &proof
                ));
                "writing_result"
            } else {
                let bytes = book
                    .read_tree(serial, &subject, &tree, &relative)
                    .map_err(|_| x_ide_text::t!("目录读取未确认，请检查文件与大小。"))?;
                let text = String::from_utf8(bytes).map_err(|_| x_ide_text::t!("只允许 UTF-8 文本。"))?;
                if text.contains('\0') {
                    return Err(stale_message().into());
                }
                if book.proof(serial, &subject, &action).map_err(why)? != proof
                    || host.query(STRAND, "used", json!({"proof":proof}))? != true
                {
                    return Err(stale_message().into());
                }
                host.save_history()?;
                args["content"] = json!(text);
                "reading_result"
            };
            self.studio
                .as_mut()
                .ok_or(stale_message())?
                .turn(tool, args, 600000)?;
            self.busy = Some(false);
            self.poll = Some(Instant::now());
            return Ok(Decision::Sent);
        }
        Err(stale_message().into())
    }
}
