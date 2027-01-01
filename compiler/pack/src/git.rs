//! 获取固定提交。只读 Git 对象，不检出工作树，不运行仓库的过滤器或子模块。
use crate::{lock::oid, Revision};
use anyhow::{bail, ensure, Context, Result};
use std::{
    fs,
    io::{self, BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

struct Temp(PathBuf);
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn git(dir: &Path) -> Command {
    let mut cmd = Command::new("git");
    cmd.current_dir(dir)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .env_remove("GIT_OBJECT_DIRECTORY")
        .env_remove("GIT_ALTERNATE_OBJECT_DIRECTORIES")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_NO_REPLACE_OBJECTS", "1")
        .env("GIT_ALLOW_PROTOCOL", "file:https:http:ssh:git")
        .args(["-c", "core.hooksPath=", "-c", "fetch.fsckObjects=true"]);
    cmd
}
fn run(cmd: &mut Command) -> Result<Vec<u8>> {
    let output = cmd
        .stdin(Stdio::null())
        .output()
        .context("cannot run `git`; check PATH")?;
    ensure!(
        output.status.success(),
        "git failed: {}",
        String::from_utf8_lossy(&output.stderr).trim()
    );
    Ok(output.stdout)
}

pub(crate) fn source(parent: &Path, url: &str, remote_parent: bool) -> Result<String> {
    ensure!(
        !url.is_empty() && !url.starts_with('-') && !url.chars().any(char::is_control),
        "invalid Git URL"
    );
    if let Some((scheme, rest)) = url.split_once("://") {
        if scheme != "file" {
            ensure!(
                matches!(scheme, "https" | "http" | "ssh" | "git"),
                "unsupported Git protocol"
            );
            let authority = rest.split('/').next().unwrap_or_default();
            ensure!(
                !authority.is_empty()
                    && (!authority.contains('@')
                        || (scheme == "ssh"
                            && !authority.split('@').next().unwrap().contains(':'))),
                "credentials are not allowed in a Git URL"
            );
            return Ok(url.into());
        }
        ensure!(
            !remote_parent,
            "a Git package cannot use a local repository"
        );
        return Ok(url.into());
    }
    if url
        .split_once(':')
        .is_some_and(|(host, _)| host.contains('@') && !host.contains(['\\', '/']))
    {
        return Ok(url.into());
    }
    ensure!(
        !remote_parent,
        "a Git package cannot use a local repository"
    );
    let path = parent.join(url);
    Ok(path
        .to_string_lossy()
        .trim_start_matches(r"\\?\")
        .replace('\\', "/"))
}

fn fetch(repo: &Path, url: &str, rev: &Revision, pin: Option<&str>) -> Result<String> {
    let reference = match rev {
        Revision::Head => "HEAD".to_string(),
        Revision::Branch(n) => format!("refs/heads/{n}"),
        Revision::Tag(n) => format!("refs/tags/{n}"),
        Revision::Rev(r) => {
            ensure!(
                (4..=64).contains(&r.len()) && r.bytes().all(|b| b.is_ascii_hexdigit()),
                "`rev` needs a hexadecimal commit id"
            );
            r.to_ascii_lowercase()
        }
    };
    run(git(repo).args(["init", "--bare", "--quiet", "--template="]))?;
    if matches!(rev, Revision::Branch(_) | Revision::Tag(_)) {
        run(git(repo).args(["check-ref-format", &reference]))
            .context("invalid Git branch or tag")?;
    }
    let mut cmd = git(repo);
    cmd.args([
        "fetch",
        "--quiet",
        "--no-tags",
        "--no-recurse-submodules",
        "--no-auto-maintenance",
    ]);
    let expr = if pin.is_none() && matches!(rev, Revision::Rev(_)) && !oid(&reference) {
        // 短提交号需要仓库的对象集消歧，不能直接作为远端 refspec。
        run(cmd.args([
            "--",
            url,
            "+refs/heads/*:refs/heads/*",
            "+refs/tags/*:refs/tags/*",
        ]))?;
        format!("{reference}^{{commit}}")
    } else {
        run(cmd.args(["--depth=1", "--", url, pin.unwrap_or(&reference)]))?;
        "FETCH_HEAD^{commit}".to_string()
    };
    let out = run(git(repo).args(["rev-parse", "--verify", "--end-of-options", &expr]))?;
    let id = std::str::from_utf8(&out)?.trim().to_owned();
    ensure!(
        oid(&id) && pin.is_none_or(|p| p == id),
        "the commit id from Git does not match the lock file"
    );
    Ok(id)
}

fn export(repo: &Path, id: &str, dest: &Path) -> Result<()> {
    let tree = run(git(repo).args(["ls-tree", "-rz", "--full-tree", id]))?;
    let mut child = git(repo)
        .args(["cat-file", "--batch"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let result = (|| -> Result<()> {
        let mut input = child.stdin.take().unwrap();
        let mut output = BufReader::new(child.stdout.take().unwrap());
        for entry in tree.split(|&c| c == 0).filter(|e| !e.is_empty()) {
            let (meta, path) = std::str::from_utf8(entry)?
                .split_once('\t')
                .context("invalid Git tree entry")?;
            if !(path.ends_with(".x") || path.rsplit('/').next() == Some("x.pack")) {
                continue;
            }
            ensure!(
                path.split('/').all(|s| !s.is_empty()
                    && !matches!(s, "." | "..")
                    && !s.eq_ignore_ascii_case(".git")
                    && !s.contains(['\\', ':'])
                    && !s.ends_with([' ', '.'])
                    && !s.chars().any(char::is_control)),
                "unsafe dependency file path {path}"
            );
            let mut parts = meta.split_whitespace();
            ensure!(
                matches!(parts.next(), Some("100644" | "100755")) && parts.next() == Some("blob"),
                "the source file must be a regular file: {path}"
            );
            let hash = parts
                .next()
                .filter(|s| oid(s))
                .context("the Git tree entry has no object id")?;
            writeln!(input, "{hash}")?;
            input.flush()?;
            let mut header = String::new();
            output.read_line(&mut header)?;
            let size: u64 = header
                .trim_end()
                .strip_prefix(&format!("{hash} blob "))
                .context("invalid Git object type")?
                .parse()?;
            let target = dest.join(path);
            fs::create_dir_all(target.parent().unwrap())?;
            let mut file = fs::File::create_new(&target)?;
            ensure!(
                io::copy(&mut output.by_ref().take(size), &mut file)? == size,
                "incomplete Git object"
            );
            let mut end = [0];
            output.read_exact(&mut end)?;
            ensure!(end == [b'\n'], "invalid end of Git object");
        }
        Ok(())
    })();
    let status = child.wait()?;
    result?;
    ensure!(status.success(), "cannot read Git objects");
    Ok(())
}

pub(crate) fn checkout(
    cache: &Path,
    url: &str,
    rev: &Revision,
    pin: Option<&str>,
    offline: bool,
) -> Result<(PathBuf, String)> {
    if let Revision::Rev(r) = rev {
        ensure!(
            pin.is_none_or(|p| p.starts_with(&r.to_ascii_lowercase())),
            "the locked commit does not match `rev`"
        );
    }
    if let Some(hash) = pin {
        let path = cache.join(hash);
        if path.join("x.pack").is_file() {
            ensure!(
                !path.is_symlink() && !path.join("x.pack").is_symlink(),
                "invalid Git cache path"
            );
            return Ok((path, hash.to_owned()));
        }
    }
    ensure!(
        !offline,
        "the locked commit or its cache is missing in offline mode"
    );
    let work = cache.join(format!(".fetch-{}", std::process::id()));
    fs::create_dir(&work)?;
    let tmp = Temp(work);
    let repo = tmp.0.join("objects.git");
    fs::create_dir(&repo)?;
    let id = fetch(&repo, url, rev, pin)?;
    let target = cache.join(&id);
    if !target.exists() {
        let dest = tmp.0.join("source");
        fs::create_dir(&dest)?;
        export(&repo, &id, &dest)?;
        if !dest.join("x.pack").is_file() {
            bail!("there is no `x.pack` at the root of commit {id}")
        }
        fs::rename(dest, &target)?;
    }
    ensure!(
        target.join("x.pack").is_file() && !target.is_symlink(),
        "the cache of commit {id} is incomplete"
    );
    Ok((target, id))
}
