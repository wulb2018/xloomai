//! 用户放行给软件的文件夹和程序（spec/fs.md）。
//!
//! 文件夹只有用户自己在选文件夹的窗口里选过的才放行。程序由智能体提出、用户同意（`host::Permits`），
//! 或者用户自己选。选过的记在应用的目录外面，应用自己改不了。

use std::{
    fs,
    path::{Path, PathBuf},
    sync::Mutex,
};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::{apps::Image, computer, settings::home};

/// 线要的一个文件夹或者程序，`x build --json` 的 `needs`。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Need {
    pub key: String,
    /// `folder` 或者 `program`。
    pub kind: String,
    #[serde(default)]
    pub optional: bool,
}

impl Need {
    pub fn is_program(&self) -> bool {
        self.kind == "program"
    }
}

/// 放行给一个依赖的东西。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Grant {
    /// 线的全名。
    pub strand: String,
    pub key: String,
    #[serde(flatten)]
    pub what: Given,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Given {
    Folder {
        folder: PathBuf,
        /// 能改里面的东西。
        write: bool,
    },
    Program {
        program: PathBuf,
    },
}

impl Given {
    /// 还在不在。拔掉的 U 盘、卸掉的程序不放行。
    fn exists(&self) -> bool {
        match self {
            Self::Folder { folder, .. } => folder.is_dir(),
            Self::Program { program } => program.is_file(),
        }
    }
}

impl Grant {
    pub fn is_for(&self, strand: &str, key: &str) -> bool {
        self.strand == strand && self.key == key
    }

    /// 给界面看的样子：`{folder, write}` 或者 `{program}`。
    pub fn show(&self) -> Value {
        json!(self.what)
    }
}

impl std::fmt::Display for Grant {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{}.{}：", self.strand, self.key)?;
        match &self.what {
            Given::Folder { folder, write } => {
                write!(f, "{}（{}）", folder.display(), if *write { "能看能改" } else { "只能看" })
            }
            Given::Program { program } => write!(f, "{}（能运行）", program.display()),
        }
    }
}

/// 界面和智能体可能同时在改。
static LOCK: Mutex<()> = Mutex::new(());

fn file(app: &str) -> PathBuf {
    home().join("folders").join(format!("{app}.json"))
}

/// 用户给过这个应用哪些文件夹。
pub fn load(app: &str) -> Vec<Grant> {
    // 读不出来就当没有：最多请用户再选一次。
    serde_json::from_str(&fs::read_to_string(file(app)).unwrap_or_default()).unwrap_or_default()
}

fn change(app: &str, change: impl FnOnce(&mut Vec<Grant>)) -> Result<(), String> {
    let _guard = LOCK.lock().unwrap();
    let mut all = load(app);
    change(&mut all);
    let text = serde_json::to_string_pretty(&all).expect("都能写成 JSON");
    fs::create_dir_all(home().join("folders"))
        .and_then(|()| fs::write(file(app), text))
        .map_err(|e| format!("记不下你选的文件夹：{e}"))
}

pub fn remember(app: &str, new: &Grant) -> Result<(), String> {
    change(app, |all| {
        all.retain(|g| !g.is_for(&new.strand, &new.key));
        all.push(new.clone());
    })
}

pub fn forget(app: &str, strand: &str, key: &str) -> Result<(), String> {
    change(app, |all| all.retain(|g| !g.is_for(strand, key)))
}

/// 这些镜像用得到、现在也还在的。`agreed` 是用户在对话里同意过的，他后来自己选的优先。
/// 不在了的留着记录，U 盘插回来又能用。
pub fn usable(picked: Vec<Grant>, agreed: &[Grant], images: &[Image]) -> Vec<Grant> {
    let mut all = Vec::new();
    for (strand, need) in wanted(images) {
        let fits = |g: &&Grant| {
            let program = matches!(g.what, Given::Program { .. });
            g.is_for(&strand, &need.key) && program == need.is_program() && g.what.exists()
        };
        all.extend(picked.iter().find(fits).or_else(|| agreed.iter().find(fits)).cloned());
    }
    all
}

/// 要用户放行的依赖，连同它的线。
pub fn wanted(images: &[Image]) -> Vec<(String, Need)> {
    let of = |i: &Image| i.needs.iter().map(|n| (i.strand.clone(), n.clone())).collect::<Vec<_>>();
    images.iter().flat_map(of).collect()
}

/// 用户选的这个文件夹能不能给。放着系统文件、密码和我们自己数据的不行，连同包着它们的。
pub fn check(chosen: &Path) -> Result<PathBuf, String> {
    let full = computer::real(&chosen.to_string_lossy())?;
    if !full.is_dir() {
        return Err(format!("{} 不是文件夹", full.display()));
    }
    let own = home();
    let own = own.canonicalize().map_or(own, |p| {
        let text = p.to_string_lossy();
        PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(&text))
    });
    if full.starts_with(&own) {
        return Err("这里放着软件自己的程序和数据，换一个文件夹".into());
    }
    let user = std::env::var_os("USERPROFILE").map(PathBuf::from);
    if own.starts_with(&full) || user.is_some_and(|u| u.starts_with(&full)) {
        return Err("这个文件夹太大，里面还有系统和别的软件的东西，选它里面的一个，例如“文档”里的".into());
    }
    Ok(full)
}

/// 试运行时用来练习的文件夹，和用户的文件没有关系。
pub fn practice(app: &str) -> PathBuf {
    home().join("practice").join(app)
}

/// 练习用的文件夹里现在有什么。
pub fn show_practice(app: &str) -> String {
    fn walk(dir: &Path, prefix: &str, out: &mut Vec<String>) {
        for e in fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = format!("{prefix}{}", e.file_name().to_string_lossy());
            match e.metadata() {
                Ok(m) if m.is_dir() => walk(&e.path(), &format!("{path}/"), out),
                Ok(m) => out.push(format!("{path}（{} 字节）", m.len())),
                Err(_) => {}
            }
        }
    }
    let mut all = Vec::new();
    walk(&practice(app), "", &mut all);
    all.sort();
    let more = all.len().saturating_sub(50);
    all.truncate(50);
    if more > 0 {
        all.push(format!("还有 {more} 个"));
    }
    all.join("\n")
}

/// 练习用的文件夹里先放好的一个文件。
pub fn put_practice(app: &str, strand: &str, key: &str, path: &str, text: &str) -> Result<(), String> {
    let good = |p: &str| {
        !p.is_empty() && !p.starts_with('.') && !p.ends_with(['.', ' ']) && !p.contains([':', '\\'])
    };
    if !path.split('/').all(good) {
        return Err(format!("`{path}` 不行：写相对于那个文件夹的路径，用 `/` 分隔"));
    }
    let to = practice(app).join(format!("{strand}.{key}")).join(path);
    fs::create_dir_all(to.parent().expect("在目录里"))
        .and_then(|()| fs::write(&to, text))
        .map_err(|e| format!("写不了练习用的文件 {path}：{e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn big_and_private_folders_are_refused() {
        let user = std::env::var("USERPROFILE").unwrap_or_default();
        for bad in [user.as_str(), &format!(r"{user}\AppData"), r"C:\", r"C:\Users", r"C:\Windows", "照片"] {
            if !bad.is_empty() {
                assert!(check(Path::new(bad)).is_err(), "{bad}");
            }
        }
    }

    #[test]
    fn what_the_user_picked_comes_first() {
        let here = std::env::current_exe().unwrap();
        let dir = here.parent().unwrap().to_path_buf();
        let grant = |key: &str, what| Grant { strand: "a.A".into(), key: key.into(), what };
        let program = |p: &Path| Given::Program { program: p.into() };
        let folder = |p: &Path| Given::Folder { folder: p.into(), write: true };
        let need = |key: &str, kind: &str| Need { key: key.into(), kind: kind.into(), optional: false };
        let image = Image {
            strand: "a.A".into(),
            path: "a".into(),
            net: vec![],
            keys: vec![],
            listen: vec![],
            needs: vec![need("git", "program"), need("photos", "folder"), need("gone", "folder")],
        };
        let agreed = [grant("git", program(Path::new("C:/none.exe"))), grant("photos", program(&here))];
        let picked = vec![grant("git", program(&here)), grant("gone", folder(&dir.join("none"))), grant("old", folder(&dir))];
        // 种类对不上的、不在了的、不再要的都不给。
        assert_eq!(usable(picked.clone(), &agreed, std::slice::from_ref(&image)), [picked[0].clone()]);
        let text = serde_json::to_string(&picked[1]).unwrap();
        assert!(text.contains("\"write\":true"), "{text}");
        assert_eq!(serde_json::from_str::<Grant>(&text).unwrap(), picked[1]);
        let text = serde_json::to_string(&picked[0]).unwrap();
        assert_eq!(serde_json::from_str::<Grant>(&text).unwrap(), picked[0]);
    }

    #[test]
    fn practice_files_stay_inside() {
        for bad in ["", "../a", "a/../../b", "/a", "C:/a", "a\\b", ".git/x", "a."] {
            assert!(put_practice("none", "a.A", "k", bad, "").is_err(), "{bad}");
        }
    }
}
