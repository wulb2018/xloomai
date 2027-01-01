//! x.lock v1。按从根清单出发的依赖名路径排序，不记录本机解析出的绝对路径。
use crate::{Depend, Pack, Revision, Source};
use anyhow::{bail, ensure, Context, Result};
use std::{collections::BTreeMap, fs, io::Write, path::Path};

#[derive(Default)]
pub(crate) struct Lock {
    // 每行的最后一列是提交号，本地路径用 "-"。
    rows: BTreeMap<String, String>,
}

fn field(s: &str) -> Result<&str> {
    ensure!(
        !s.is_empty() && !s.chars().any(char::is_control),
        "a lock file field is empty or has control characters"
    );
    Ok(s)
}

pub(crate) fn oid(s: &str) -> bool {
    matches!(s.len(), 40 | 64) && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn source(d: &Depend) -> Result<String> {
    let (kind, target) = match &d.source {
        Source::Path(p) => ("path", p),
        Source::Git(p) => ("git", p),
    };
    let (sel, v) = match &d.revision {
        Revision::Head => ("-", "-"),
        Revision::Tag(v) => ("tag", field(v)?),
        Revision::Branch(v) => ("branch", field(v)?),
        Revision::Rev(v) => ("rev", field(v)?),
    };
    let req = d.req.as_ref().map_or("-", |r| r.text.as_str());
    Ok(format!("{req}\t{kind}\t{}\t{sel}\t{v}", field(target)?))
}

impl Lock {
    pub(crate) fn read(path: &Path) -> Result<(Self, Option<String>)> {
        let text = match fs::read_to_string(path) {
            Ok(s) => s.replace("\r\n", "\n"),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Ok((Self::default(), None))
            }
            Err(e) => return Err(e.into()),
        };
        let mut lines = text.lines();
        ensure!(lines.next() == Some("x.lock 1"), "unknown x.lock version");
        let mut lock = Self::default();
        for (i, line) in lines.enumerate() {
            let cols: Vec<_> = line.split('\t').collect();
            let [id, version, req, kind, path, sel, value, commit] = cols.as_slice() else {
                bail!("wrong number of columns on line {} of x.lock", i + 2)
            };
            for s in &cols {
                field(s)?;
            }
            ensure!(
                id.split('.')
                    .all(|n| !n.is_empty()
                        && n.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'))
                    && version.split('.').count() == 3
                    && version.split('.').all(|n| n.parse::<u64>().is_ok())
                    && (*req == "-"
                        || ((1..=3).contains(&req.split('.').count())
                            && req.split('.').all(|n| n.parse::<u64>().is_ok())))
                    && match *kind {
                        "path" => *commit == "-" && *sel == "-" && *value == "-",
                        "git" =>
                            oid(commit)
                                && (matches!(*sel, "branch" | "rev" | "tag")
                                    || (*sel == "-" && *value == "-")),
                        _ => false,
                    },
                "line {} of x.lock is invalid",
                i + 2
            );
            let row = format!("{version}\t{req}\t{kind}\t{path}\t{sel}\t{value}\t{commit}");
            ensure!(
                lock.rows.insert(id.to_string(), row).is_none(),
                "duplicate dependency {id} in x.lock"
            );
        }
        Ok((lock, Some(text)))
    }

    pub(crate) fn pinned(&self, id: &str, d: &Depend) -> Result<Option<&str>> {
        let key = source(d)?;
        let Some(row) = self.rows.get(id) else {
            return Ok(None);
        };
        let (_, rest) = row.split_once('\t').unwrap();
        let (src, commit) = rest.rsplit_once('\t').unwrap();
        Ok((src == key && commit != "-").then_some(commit))
    }
    pub(crate) fn add(
        &mut self,
        id: String,
        d: &Depend,
        p: &Pack,
        commit: Option<&str>,
    ) -> Result<()> {
        let row = format!("{}\t{}\t{}", p.version, source(d)?, commit.unwrap_or("-"));
        self.rows.insert(id, row);
        Ok(())
    }
    pub(crate) fn save(&self, path: &Path, old: Option<&str>, locked: bool) -> Result<()> {
        let mut out = "x.lock 1\n".to_string();
        for (id, row) in &self.rows {
            out.push_str(&format!("{id}\t{row}\n"));
        }
        if old == Some(&out) {
            return Ok(());
        }
        ensure!(!locked, "`--locked` needs an x.lock that matches the manifest and the actual dependencies exactly");
        let tmp = path.with_file_name(format!(".x.lock.{}.tmp", std::process::id()));
        let mut file = fs::File::create_new(&tmp).context("cannot create a temporary lock file")?;
        let result = (|| {
            file.write_all(out.as_bytes())?;
            file.sync_all()?;
            drop(file);
            fs::rename(&tmp, path)
        })();
        if result.is_err() {
            let _ = fs::remove_file(tmp);
        }
        result.context("cannot write x.lock")
    }
}
