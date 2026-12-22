//! 应用的 exe：前面是 IDE 自己这个程序，尾部附上应用的镜像、界面、源码和工具。
//!
//! 所以每个应用都带着和 IDE 一样的智能体，也带着编译器：IDE 关掉以后自己就能接着开发，
//! 复制到别的电脑也能打开。
//!
//! 格式：程序 | 各个文件 | 目录（JSON）| 目录的长度（8 字节）| `XLOOMAPP`

use std::{
    fs::{self, File},
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::OnceLock,
};

use serde::{Deserialize, Serialize};

use crate::{
    apps::Image,
    host::Permits,
    settings::home,
    site::{Look, Site},
};

const MAGIC: &[u8; 8] = b"XLOOMAPP";

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Manifest {
    /// 应用的包名，例如 `ledger`。
    pub name: String,
    pub look: Look,
    /// 第几版，每交付一次加一。
    pub version: u32,
    /// 用户在交付时同意过的权限。
    pub permits: Permits,
    /// 各根线的镜像，`path` 是 `image/` 里的文件名。
    #[serde(default)]
    pub images: Vec<Image>,
    /// 工具的内容算出来的记号，一样的只放一份。
    #[serde(default)]
    pub tools: String,
    /// 各个文件的位置。目录写进去以前是空的。
    #[serde(default)]
    pub parts: Vec<Part>,
    /// 前面的程序有多长。
    #[serde(default)]
    pub base: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Part {
    /// `image/`、`ui/`、`src/`、`tool/` 开头。
    pub path: String,
    pub at: u64,
    pub len: u64,
}

#[derive(Clone, Debug)]
pub struct Package {
    pub about: Manifest,
    file: PathBuf,
}

impl Package {
    /// 读一个 exe 尾部的应用。没有附东西的返回 `None`。
    pub fn read(path: &Path) -> Option<Self> {
        let mut file = File::open(path).ok()?;
        let end = file.metadata().ok()?.len();
        file.seek(SeekFrom::Start(end.checked_sub(16)?)).ok()?;
        let mut tail = [0; 16];
        file.read_exact(&mut tail).ok()?;
        if &tail[8..] != MAGIC {
            return None;
        }
        let len = u64::from_le_bytes(tail[..8].try_into().unwrap());
        let start = end.checked_sub(16)?.checked_sub(len)?;
        file.seek(SeekFrom::Start(start)).ok()?;
        let mut text = vec![0; usize::try_from(len).ok()?];
        file.read_exact(&mut text).ok()?;
        let about: Manifest = serde_json::from_slice(&text).ok()?;
        let good = |p: &Part| p.at.checked_add(p.len).is_some_and(|e| e <= start) && safe(&p.path);
        about.parts.iter().all(good).then(|| Self { about, file: path.into() })
    }

    pub fn get(&self, part: &Part) -> Result<Vec<u8>, String> {
        let failed = |e| format!("读不了 {}：{e}", self.file.display());
        let mut file = File::open(&self.file).map_err(failed)?;
        file.seek(SeekFrom::Start(part.at)).map_err(failed)?;
        let mut data = vec![0; part.len as usize];
        file.read_exact(&mut data).map_err(failed)?;
        Ok(data)
    }

    /// 某一类文件，去掉前缀。
    pub fn list(&self, kind: &str) -> Result<Vec<(String, Vec<u8>)>, String> {
        let mine = |p: &&Part| p.path.starts_with(kind);
        let mut out = Vec::new();
        for part in self.about.parts.iter().filter(mine) {
            out.push((part.path[kind.len()..].to_string(), self.get(part)?));
        }
        Ok(out)
    }

    pub fn site(&self) -> Result<Site, String> {
        let files = self.list("ui/")?.into_iter().collect();
        Ok(Site { look: self.about.look.clone(), files: std::sync::Arc::new(files) })
    }

    /// 某一类文件放到磁盘上。已经有一样大的就不再写：几个应用共用同一份工具。
    fn unpack(&self, kind: &str, to: &Path) -> Result<Vec<PathBuf>, String> {
        let mut out = Vec::new();
        for part in self.about.parts.iter().filter(|p| p.path.starts_with(kind)) {
            let path = to.join(&part.path[kind.len()..]);
            if fs::metadata(&path).map_or(true, |m| m.len() != part.len) {
                let failed = |e| format!("写不了 {}：{e}", path.display());
                fs::create_dir_all(path.parent().expect("在目录里")).map_err(failed)?;
                let near = path.with_extension(format!("{}.new", std::process::id()));
                fs::write(&near, self.get(part)?).map_err(failed)?;
                if let Err(e) = fs::rename(&near, &path) {
                    let _ = fs::remove_file(&near);
                    // 另一个应用刚写好并且正在用。
                    if fs::metadata(&path).map_or(true, |m| m.len() != part.len) {
                        return Err(failed(e));
                    }
                }
            }
            out.push(path);
        }
        Ok(out)
    }

    /// 编译器和宿主。按内容分目录，新旧版本互不影响。
    pub fn tools(&self) -> Result<PathBuf, String> {
        let to = home().join("bin").join(&self.about.tools);
        self.unpack("tool/", &to)?;
        Ok(to)
    }

    /// 镜像，放到这一版自己的目录里。
    pub fn images(&self) -> Result<Vec<Image>, String> {
        let about = &self.about;
        let to = home().join("build").join(&about.name).join("live");
        let _ = fs::remove_dir_all(&to);
        self.unpack("image/", &to)?;
        let place = |i: &Image| Image { path: to.join(&i.path), ..i.clone() };
        Ok(about.images.iter().map(place).collect())
    }

    /// 源码不在了（例如复制到了别的电脑），用带着的这一份放回去。
    pub fn restore_source(&self) -> Result<(), String> {
        let to = home().join("apps").join(&self.about.name);
        if !to.join("x.pack").is_file() {
            self.unpack("src/", &to)?;
        }
        Ok(())
    }
}

/// 只收相对的、不往外跑的路径。
fn safe(path: &str) -> bool {
    !path.contains([':', '\\']) && path.split('/').all(|p| !p.is_empty() && p != "." && p != "..")
}

/// 自己带着的应用。IDE 没有。
pub fn mine() -> Option<&'static Package> {
    static MINE: OnceLock<Option<Package>> = OnceLock::new();
    MINE.get_or_init(|| Package::read(&std::env::current_exe().ok()?)).as_ref()
}

/// 写一个应用的 exe，前面的程序取自 `from`。`icon` 给它换图标。
pub fn write(
    from: &Path,
    to: &Path,
    mut about: Manifest,
    parts: Vec<(String, Vec<u8>)>,
    icon: impl FnOnce(&Path) -> Result<(), String>,
) -> Result<(), String> {
    let failed = |e| format!("写不了 {}：{e}", to.display());
    let mut base = fs::read(from).map_err(|e| format!("读不了 {}：{e}", from.display()))?;
    // 去掉它自己附着的应用。
    if let Some(old) = Package::read(from) {
        base.truncate(old.about.base as usize);
    }
    about.tools = mark(parts.iter().filter(|p| p.0.starts_with("tool/")));
    let near = beside(to)?;
    fs::write(&near, base).map_err(failed)?;
    let done = icon(&near).and_then(|()| {
        let mut file = fs::OpenOptions::new().append(true).open(&near).map_err(failed)?;
        let mut at = file.metadata().map_err(failed)?.len();
        about.base = at;
        about.parts.clear();
        for (path, data) in &parts {
            file.write_all(data).map_err(failed)?;
            about.parts.push(Part { path: path.clone(), at, len: data.len() as u64 });
            at += data.len() as u64;
        }
        let text = serde_json::to_vec(&about).expect("都能写成 JSON");
        file.write_all(&text).map_err(failed)?;
        file.write_all(&(text.len() as u64).to_le_bytes()).map_err(failed)?;
        file.write_all(MAGIC).and_then(|()| file.sync_all()).map_err(failed)
    });
    if let Err(why) = done {
        let _ = fs::remove_file(&near);
        return Err(why);
    }
    change(&near, to)
}

/// 先写到旁边的这个文件里。
fn beside(to: &Path) -> Result<PathBuf, String> {
    let dir = to.parent().expect("在目录里");
    fs::create_dir_all(dir).map_err(|e| format!("建不了 {}：{e}", dir.display()))?;
    Ok(to.with_extension("new"))
}

/// 整个换成别的内容，例如换版本没成时放回旧的。
pub fn put(to: &Path, fill: impl FnOnce(&mut File) -> std::io::Result<()>) -> Result<(), String> {
    let near = beside(to)?;
    let done = File::create(&near).and_then(|mut f| fill(&mut f).and_then(|()| f.sync_all()));
    done.map_err(|e| format!("写不了 {}：{e}", near.display()))?;
    change(&near, to)
}

/// 正在运行的 exe 不能覆盖，但是可以改名。旧的下次启动时清掉。
fn change(near: &Path, to: &Path) -> Result<(), String> {
    let failed = |e| format!("写不了 {}：{e}", to.display());
    let had = to.exists();
    // 一次运行里可能换好几版，每次的旧文件名字都不同。
    let free = |n: &u32| !to.with_extension(format!("{n}.old")).exists();
    let old = to.with_extension(format!("{}.old", (1..).find(free).expect("总有空的")));
    if had {
        fs::rename(to, &old).map_err(failed)?;
    }
    if let Err(e) = fs::rename(near, to) {
        if had {
            let _ = fs::rename(&old, to);
        }
        return Err(failed(e));
    }
    let _ = fs::remove_file(&old);
    Ok(())
}

fn mark<'a>(parts: impl Iterator<Item = &'a (String, Vec<u8>)>) -> String {
    let mut mark = 0xcbf2_9ce4_8422_2325u64;
    for (path, data) in parts {
        for b in path.bytes().chain(data.iter().copied()) {
            mark = (mark ^ b as u64).wrapping_mul(0x100_0000_01b3);
        }
    }
    format!("{mark:016x}")
}

/// 清掉换下来的旧 exe。还在用的删不掉，下次再说。
pub fn clean(exe: &Path) {
    let (Some(dir), Some(stem)) = (exe.parent(), exe.file_stem().and_then(|s| s.to_str())) else {
        return;
    };
    for e in fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = e.file_name().into_string().unwrap_or_default();
        if name.starts_with(&format!("{stem}.")) && name.ends_with(".old") {
            let _ = fs::remove_file(e.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let dir = std::env::temp_dir().join(format!("x_payload_{}", std::process::id()));
        let to = dir.join("记账本.exe");
        let look = Look { title: "记账本".into(), width: 300, height: 400, resizable: false };
        let about = Manifest {
            name: "ledger".into(),
            look,
            version: 3,
            ..Manifest::default()
        };
        let parts = vec![
            ("ui/index.html".to_string(), "<p>好</p>".as_bytes().to_vec()),
            ("ui/app.json".to_string(), Vec::new()),
            ("src/x.pack".to_string(), b"pack ledger @0.1.0\n".to_vec()),
        ];
        // 写两次：第二次用第一次的做底，还要能换掉它。
        let me = std::env::current_exe().unwrap();
        for from in [&me, &to] {
            write(from, &to, about.clone(), parts.clone(), |_| Ok(())).unwrap();
        }
        let p = Package::read(&to).unwrap();
        assert_eq!((p.about.version, p.about.look.title.as_str()), (3, "记账本"));
        assert_eq!(p.about.base, fs::metadata(std::env::current_exe().unwrap()).unwrap().len());
        assert_eq!(p.site().unwrap().files["index.html"], "<p>好</p>".as_bytes());
        assert_eq!(p.list("src/").unwrap()[0].0, "x.pack");
        assert!(Package::read(&std::env::current_exe().unwrap()).is_none());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn paths_stay_inside() {
        assert!(safe("ui/a.js"));
        for bad in ["../a", "ui/../../a", "C:/a", "ui\\a", "/a", "ui//a"] {
            assert!(!safe(bad), "{bad}");
        }
    }
}
