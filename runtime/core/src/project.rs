//! 线改自己的项目（spec/project.md）。只碰一个目录里的源码，只启动 `x` 这一个程序。
//! 这里不涉及线的内存，和线的交界在 `runtime/v5/project.rs`。

mod files;
pub(crate) use files::replace;
mod tool;

use crate::child::Stop;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

/// 交给线去改的一个项目，用 [`Runtime::allow_project`](crate::Runtime::allow_project) 放行。
#[derive(Clone)]
pub struct Project {
    root: PathBuf,
    images: Option<PathBuf>,
    tool: Option<PathBuf>,
    check: Duration,
    run: Duration,
}

impl Project {
    pub fn new(dir: &Path) -> Self {
        Self {
            root: dir.into(),
            images: None,
            tool: None,
            check: Duration::from_secs(60),
            run: Duration::from_secs(300),
        }
    }
    /// 编译出来的镜像放在哪里，默认是项目目录下的 `build`。每次编译用一个新的子目录。
    /// 要能换上这些镜像，还得用 `allow_reweave` 或 `allow_manage` 放行同一个目录。
    pub fn images(mut self, dir: &Path) -> Self {
        self.images = Some(dir.into());
        self
    }
    /// `x` 的位置，默认和宿主程序放在一起。
    pub fn tool(mut self, x: &Path) -> Self {
        self.tool = Some(x.into());
        self
    }
    /// 检查的时限，和测试、编译的时限。
    pub fn limits(mut self, check: Duration, run: Duration) -> Self {
        (self.check, self.run) = (check, run);
        self
    }

    pub(crate) fn open(self) -> Result<Opened, String> {
        let real = |dir: &Path| {
            let found = dir.canonicalize().ok().filter(|d| d.is_dir());
            found.ok_or_else(|| format!("directory does not exist: {}", dir.display()))
        };
        let root = real(&self.root).map_err(|e| format!("project {e}"))?;
        let images = self.images.unwrap_or_else(|| root.join("build"));
        std::fs::create_dir_all(&images)
            .map_err(|e| format!("cannot create image directory {}: {e}", images.display()))?;
        let images = real(&images)?;
        if root.starts_with(&images) {
            return Err(format!(
                "image directory {} contains the project directory",
                plain(&images).display()
            ));
        }
        let name = format!("x{}", std::env::consts::EXE_SUFFIX);
        let beside = || Some(std::env::current_exe().ok()?.parent()?.join(&name));
        let tool = self.tool.or_else(beside).unwrap_or_default();
        let tool = tool
            .canonicalize()
            .ok()
            .filter(|p| p.is_file())
            .ok_or_else(|| {
                format!(
                    "cannot find {name} ({}), which is needed to check and build the project",
                    tool.display()
                )
            })?;
        Ok(Opened {
            root,
            images,
            tool,
            check: self.check,
            run: self.run,
        })
    }
}

/// 核对过、路径都已解析的项目。
pub(crate) struct Opened {
    pub root: PathBuf,
    images: PathBuf,
    tool: PathBuf,
    check: Duration,
    run: Duration,
}

pub(crate) struct Change {
    pub path: String,
    pub text: Option<String>,
    pub base: Option<String>,
}

pub(crate) enum Request {
    List,
    Read(String),
    Write(Vec<Change>),
    Check,
    Test,
    Build,
}

pub(crate) struct Entry {
    pub path: String,
    pub size: u64,
    pub rev: String,
}

pub(crate) struct Fix {
    pub line: u32,
    pub col: u32,
    pub len: u32,
    pub replace: String,
}

pub(crate) struct Problem {
    pub file: String,
    pub line: u32,
    pub col: u32,
    pub code: String,
    pub warning: bool,
    pub message: String,
    pub hint: Option<String>,
    pub fix: Option<Fix>,
}

/// 没有通过的测试。
pub(crate) struct Failed {
    pub name: String,
    pub file: String,
    pub line: u32,
    pub text: String,
}

pub(crate) enum Answer {
    List(Vec<Entry>),
    Read {
        text: String,
        rev: String,
    },
    Write,
    Check(Vec<Problem>),
    Test {
        problems: Vec<Problem>,
        passed: u64,
        failures: Vec<Failed>,
    },
    /// 镜像是线的全名和路径。
    Build {
        problems: Vec<Problem>,
        images: Vec<(String, String)>,
    },
}

/// 顺序和 `std.project.ProjectErr` 的分支相同。
#[derive(Debug)]
pub(crate) enum Failure {
    BadPath(String),
    Missing(String),
    Stale(String),
    NotText(String),
    TooLarge(String),
    Denied(String),
    Timeout,
    Failed(String),
}

impl Opened {
    pub(crate) fn perform(&self, request: Request, stop: &Arc<Stop>) -> Result<Answer, Failure> {
        match request {
            Request::List => self.list().map(Answer::List),
            Request::Read(path) => self.read(&path),
            Request::Write(changes) => self.write(&changes).map(|_| Answer::Write),
            Request::Check => self.check(stop),
            Request::Test => self.test(stop),
            Request::Build => self.build(stop),
        }
    }
}

/// 去掉 Windows 的 `\\?\` 前缀，别的程序不一定认识它。
fn plain(path: &Path) -> PathBuf {
    match path.to_str().and_then(|p| p.strip_prefix(r"\\?\")) {
        Some(p) if !p.starts_with("UNC\\") => p.into(),
        _ => path.into(),
    }
}
