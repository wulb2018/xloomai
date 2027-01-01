//! 由宿主保管的 key。每个 key 绑定一个地址，两样存在同一条里，应用只能按名字使用。
//!
//! Windows 存进凭据管理器的“普通凭据”，Linux 存进只有本人能读的文件。

#[cfg_attr(windows, path = "windows.rs")]
#[cfg_attr(not(windows), path = "file.rs")]
mod store;
pub mod vault;

use x_xir::check_key_name as check_name;
use zeroize::Zeroizing;

/// 平常用的那一组。测试用别的组，不碰用户自己的 key。
pub const DEFAULT: &str = "xloom";
/// 回答里出现 key 时要遮住。太短的会碰巧和别的文字相同，所以不收。
pub const MIN_KEY: usize = 8;
/// 凭据管理器一条最多 2560 字节，按 UTF-16 存，两个系统用同样的上限。
pub const MAX_KEY: usize = 1280;

/// key 的内容。用完清零，打印时不显示。
pub struct Secret(Zeroizing<String>);

impl Secret {
    pub fn new(text: String) -> Self {
        Self(Zeroizing::new(text))
    }
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("***")
    }
}

/// 不含内容的一条。
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Entry {
    pub name: String,
    /// `主机:端口`，小写。
    pub to: String,
}

pub struct Keys(store::Store);

impl Keys {
    /// 打开一组 key。组名的规则和 key 的名字相同。
    pub fn open(group: &str) -> Result<Self, String> {
        check_name(group).map_err(|e| format!("invalid group name: {e}"))?;
        store::Store::open(group).map(Self)
    }
    /// 存一个 key，已有同名的就换掉。返回原来有没有。
    pub fn set(&self, name: &str, to: &str, key: &Secret) -> Result<bool, String> {
        let to = check(name, to)?;
        content(key.expose())?;
        self.0.set(name, &to, key.expose())
    }
    /// 每次用的时候再读，换了 key 马上生效。
    pub fn get(&self, name: &str) -> Result<Option<(Secret, String)>, String> {
        check_name(name).map_err(|e| format!("invalid key name: {e}"))?;
        let Some((key, to)) = self.0.get(name)? else {
            return Ok(None);
        };
        // 内容和地址可能是在系统的界面里手工改的，所以再检查一遍。
        let to = content(key.expose()).and_then(|_| address(&to));
        let to = to.map_err(|e| format!("the stored {name} cannot be used: {e}"))?;
        Ok(Some((key, to)))
    }
    pub fn list(&self) -> Result<Vec<Entry>, String> {
        let mut all = self.0.list()?;
        all.sort();
        Ok(all)
    }
    /// 返回原来有没有。
    pub fn remove(&self, name: &str) -> Result<bool, String> {
        check_name(name).map_err(|e| format!("invalid key name: {e}"))?;
        self.0.remove(name)
    }
}

fn content(key: &str) -> Result<(), String> {
    if !(MIN_KEY..=MAX_KEY).contains(&key.len()) {
        return Err(format!("a key must have {MIN_KEY} to {MAX_KEY} characters"));
    }
    // 只能放在请求头里，所以只收头部允许的字符。常见的原因是多复制了空格或换行。
    if !key.bytes().all(|b| b.is_ascii_graphic()) {
        return Err("the key has a space, a line break or a non-ASCII character; check whether too much was copied".into());
    }
    Ok(())
}

/// 检查名字和地址，返回补上端口的地址。让人输入 key 以前先调用，免得白输一遍。
pub fn check(name: &str, to: &str) -> Result<String, String> {
    check_name(name).map_err(|e| format!("invalid key name: {e}"))?;
    address(to)
}

/// 只收一个确定的主机，不收通配。没写端口时是 443。
fn address(to: &str) -> Result<String, String> {
    if to.contains('*') {
        return Err("a key needs one exact address, without `*`".into());
    }
    x_xir::check_net_pattern(to)
        .map_err(|e| format!("invalid address: {e}; write `host` or `host:port`"))?;
    let port = match to.rsplit_once(':') {
        Some((host, _)) => !host.starts_with('[') || host.ends_with(']'),
        None => false,
    };
    let to = to.to_ascii_lowercase();
    Ok(if port { to } else { format!("{to}:443") })
}
