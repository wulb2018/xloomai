//! 用户放行给软件的文件夹（spec/fs.md）。
//!
//! 只有用户自己在选文件夹的窗口里选过的才放行。记在应用的目录外面，应用自己改不了。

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

/// 放行给一个依赖的文件夹。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Grant {
    /// 线的全名。
    pub strand: String,
    pub key: String,
    pub folder: PathBuf,
    /// 能改里面的东西。
    pub write: bool,
}

impl Grant {
    pub fn is_for(&self, strand: &str, key: &str) -> bool {
        self.strand == strand && self.key == key
    }

    /// 给界面看的样子。
    pub fn show(&self) -> Value {
        json!({"folder": self.folder, "write": self.write})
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

/// 这些镜像用得到、现在也还在的。拔掉的 U 盘不放行，但是留着记录，插回来又能用。
pub fn usable(app: &str, images: &[Image]) -> Vec<Grant> {
    let wanted = |g: &Grant| {
        let needs = images.iter().filter(|i| i.strand == g.strand).flat_map(|i| &i.needs);
        needs.into_iter().any(|n| n.key == g.key && n.kind == "folder")
    };
    load(app).into_iter().filter(|g| wanted(g) && g.folder.is_dir()).collect()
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
    fn practice_files_stay_inside() {
        for bad in ["", "../a", "a/../../b", "/a", "C:/a", "a\\b", ".git/x", "a."] {
            assert!(put_practice("none", "a.A", "k", bad, "").is_err(), "{bad}");
        }
    }
}
