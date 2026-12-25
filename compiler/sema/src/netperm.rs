//! 网络权限和入站（spec/net.md 第 3、4 节）：`x.pack` 的 `allow net`、`allow key`、`listen`。
//!
//! - 根包（命令行给出的包）自己写的、不带 `for` 的 `allow net` 是它的范围；依赖的包得到的是各个根包
//!   用 `allow net "..." for 包名` 授予它的。依赖自己写的 `allow net` 只是请求，用在提示里。
//! - 线 `need` 了 `std.net` 的 受管网络接口，所在的包却没有范围，报 X0480。根包的线报在 `need` 这一行；依赖的线
//!   要根包来改，报在根包的 `x.pack` 上。
//! - `allow key` 的规则和 `allow net` 一样；依赖请求了、根包没有授予时只报警告 X0483（net.md 3.1）。
//! - `listen` 只看根包的；依赖里的报警告 X0482，也报在根包的 `x.pack` 上。

use std::collections::BTreeMap;

use x_syntax::ast::{ItemKind, MemberKind};
use x_syntax::Diag;

use crate::check::Query;
use crate::load::{FileId, Package, PkgId, World};
use crate::ty::{Ty, TypeId};

/// 包 `p` 依赖图里的包（直接和间接的，不含它自己）：包 → 经过的直接依赖在 `p` 的清单里的行号。
pub fn closure(w: &World, p: PkgId) -> BTreeMap<PkgId, u32> {
    let mut out = BTreeMap::new();
    let mut todo: Vec<(PkgId, u32)> = w.packages[p].deps.iter().map(|d| (d.pkg, d.line)).collect();
    while let Some((q, line)) = todo.pop() {
        if q == p || out.contains_key(&q) {
            continue;
        }
        out.insert(q, line);
        todo.extend(w.packages[q].deps.iter().map(|d| (d.pkg, line)));
    }
    out
}

/// 包 `p` 得到的网络范围（模式，去重、保持顺序）。
pub fn scope(w: &World, p: PkgId) -> Vec<String> {
    granted(w, p, |pk| pk.allows.iter().map(|a| (a.pattern.as_str(), a.to.as_deref())).collect())
}

/// 包 `p` 可以用的 key 的名字（net.md 3.1；去重、保持顺序）。
pub fn keys(w: &World, p: PkgId) -> Vec<String> {
    granted(w, p, |pk| pk.keys.iter().map(|k| (k.name.as_str(), k.to.as_deref())).collect())
}

/// 根包得到自己写的、不带 `for` 的；依赖得到各个根包用 `for` 授予它的。`rows`：一个包写的（内容，授予谁）。
fn granted(w: &World, p: PkgId, rows: impl Fn(&Package) -> Vec<(&str, Option<&str>)>) -> Vec<String> {
    let pk = &w.packages[p];
    let mut out: Vec<String> = Vec::new();
    let mut add = |s: &str| {
        if !out.iter().any(|x| x == s) {
            out.push(s.to_string());
        }
    };
    if pk.is_root {
        rows(pk).into_iter().filter(|(_, to)| to.is_none()).for_each(|(s, _)| add(s));
        return out;
    }
    for (r, rp) in w.packages.iter().enumerate() {
        if rp.is_root && closure(w, r).contains_key(&p) {
            rows(rp).into_iter().filter(|(_, to)| *to == Some(pk.name.as_str())).for_each(|(s, _)| add(s));
        }
    }
    out
}

/// 根包 `listen` 到线 `strand` 的行：地址、`give` 的键。
pub fn listens_of<'w>(w: &'w World, p: PkgId, strand: &str) -> Vec<&'w crate::pack::Listen> {
    let pk = &w.packages[p];
    if !pk.is_root {
        return Vec::new();
    }
    pk.listens.iter().filter(|l| l.strand == strand).collect()
}

/// 由宿主提供的、要网络范围的接口。
const CLIENTS: [&str; 8] = ["Http", "Live", "Socket", "Resolver", "Listener", "Tcp", "Udp", "Server"];

/// 降级与前端核对同一份接口清单。地址范围和宿主 key 是两项独立能力。
pub fn requires_scope(iface: &str) -> bool {
    iface.strip_prefix("std.net.").is_some_and(|name| CLIENTS.contains(&name))
}

/// `std.net` 里的类型。
fn is_net(w: &World, ty: &Ty, name: &str) -> bool {
    matches!(ty, Ty::Iface(TypeId { m, name: n }) if Some(*m) == w.std_mods.get("net").copied() && n == name)
}

/// 检查。`checked` 是做过类型检查的文件。返回文件上的诊断和根包清单上的诊断。
pub fn check(w: &World, q: &mut Query, checked: &[FileId]) -> (Vec<(FileId, Diag)>, Vec<(PkgId, Diag)>) {
    let mut fds = Vec::new();
    let mut pds = Vec::new();

    // 要联网的线：包 → （线名，要的接口）（单文件模块直接报）。
    let mut wants: BTreeMap<PkgId, Vec<(String, &str)>> = BTreeMap::new();
    for &f in checked {
        let file = &w.files[f];
        if file.test || w.is_std(file.module) {
            continue;
        }
        let Some(ast) = &file.ast else { continue };
        for item in &ast.items {
            let ItemKind::Strand(s) = &item.kind else { continue };
            for m in &s.members {
                let MemberKind::Need(n) = &m.kind else { continue };
                let ty = q.iface_ref(f, &n.iface);
                let Some(what) = CLIENTS.into_iter().find(|c| is_net(w, &ty, c)) else { continue };
                let sname = &s.name.name;
                match w.modules[file.module].pkg {
                    None => fds.push((
                        f,
                        Diag::new("X0480", m.pos.line, m.pos.col, format!("线 `{sname}` 要联网（need net.{what}），单文件程序没有网络权限"))
                            .hint("在这个目录建 x.pack（第一行 `pack 名字 @0.1.0`），再写 `allow net \"主机:端口\"`；任何地址写 `allow net \"*\"`（net.md 第 3 节）"),
                    )),
                    Some(p) if w.packages[p].is_root => {
                        if scope(w, p).is_empty() {
                            fds.push((
                                f,
                                Diag::new("X0480", m.pos.line, m.pos.col, format!("线 `{sname}` 要联网（need net.{what}），包 `{}` 却没有网络权限", w.packages[p].name))
                                    .hint("在 x.pack 里写 `allow net \"主机:端口\"`，任何地址写 `allow net \"*\"`（net.md 第 3 节）"),
                            ));
                        }
                    }
                    Some(p) => {
                        let v = wants.entry(p).or_default();
                        if !v.iter().any(|(s, _)| s == sname) {
                            v.push((sname.clone(), what));
                        }
                    }
                }
            }
        }
    }

    for (r, rp) in w.packages.iter().enumerate() {
        if !rp.is_root {
            continue;
        }
        let deps = closure(w, r);
        // 依赖的线要联网，根包却没有授予。
        for (&p, &line) in &deps {
            let pk = &w.packages[p];
            if let Some(strands) = wants.get(&p) {
                let granted = rp.allows.iter().any(|a| a.to.as_deref() == Some(pk.name.as_str()));
                if !granted {
                    let names: Vec<&str> = strands.iter().map(|(s, _)| s.as_str()).collect();
                    let asked: Vec<&str> = pk.allows.iter().filter(|a| a.to.is_none()).map(|a| a.pattern.as_str()).collect();
                    let hint = if asked.is_empty() {
                        format!("在根包的 x.pack 里写 `allow net \"主机:端口\" for {}`（net.md 第 3 节）", pk.name)
                    } else {
                        let lines: Vec<String> = asked.iter().map(|a| format!("`allow net \"{a}\" for {}`", pk.name)).collect();
                        format!("`{}` 自己请求的范围是 {}；同意的话在根包的 x.pack 里写 {}", pk.name, asked.join("、"), lines.join("、"))
                    };
                    pds.push((
                        r,
                        Diag::new("X0480", line, 1, format!("依赖 `{}` 的线 `{}` 要联网（need net.{}），根包没有授予它网络权限", pk.name, names.join("`、`"), strands[0].1)).hint(hint),
                    ));
                }
            }
            // 依赖要用 key，根包没有授予：运行时会返回 NetErr.denied，先提醒。
            if wants.contains_key(&p) {
                let given = keys(w, p);
                let missing: Vec<&str> = pk.keys.iter().filter(|k| k.to.is_none() && !given.contains(&k.name)).map(|k| k.name.as_str()).collect();
                if !missing.is_empty() {
                    let lines: Vec<String> = missing.iter().map(|k| format!("`allow key \"{k}\" for {}`", pk.name)).collect();
                    pds.push((
                        r,
                        Diag::new("X0483", line, 1, format!("依赖 `{}` 要用 key `{}`，根包没有授予", pk.name, missing.join("`、`")))
                            .hint(format!("同意的话在根包的 x.pack 里写 {}；不同意就不用管，用到时它会得到 NetErr.denied（net.md 3.1）", lines.join("、"))),
                    ));
                }
            }
            // 依赖里的 listen 不生效。
            for l in &pk.listens {
                pds.push((
                    r,
                    Diag::new("X0482", line, 1, format!("依赖 `{}` 的 x.pack 第 {} 行写了 `listen \"{}\"`，不生效：只有根包的 listen 生效", pk.name, l.line, l.addr))
                        .hint("要对外提供服务，在根包里写一根 give net.Handler@1 的线，在根包的 x.pack 里 listen 它（net.md 第 4 节）"),
                ));
            }
        }
        // `for` 后面的名字要在依赖图里。
        let nets = rp.allows.iter().map(|a| ("net", &a.pattern, &a.to, a.line));
        for (what, text, to, at) in nets.chain(rp.keys.iter().map(|k| ("key", &k.name, &k.to, k.line))) {
            let Some(to) = to else { continue };
            if !deps.keys().any(|&p| w.packages[p].name == *to) {
                let names: Vec<&str> = deps.keys().map(|&p| w.packages[p].name.as_str()).collect();
                let hint = if names.is_empty() { "这个包没有依赖；授予自己的不写 `for`".to_string() } else { format!("依赖图里的包：{}", names.join("、")) };
                pds.push((r, Diag::new("X0150", at, 1, format!("`allow {what} \"{text}\" for {to}`：依赖图里没有包 `{to}`")).hint(hint)));
            }
        }
        // listen：地址不重复；`to 线名.键` 是根包里唯一的线 give 的 net.Handler@1。
        let mut seen: BTreeMap<&str, u32> = BTreeMap::new();
        for l in &rp.listens {
            if let Some(first) = seen.get(l.addr.as_str()) {
                pds.push((r, Diag::new("X0481", l.line, 1, format!("地址 `{}` 在第 {first} 行已经 listen 了", l.addr)).hint("同一个地址只能接一根线")));
                continue;
            }
            seen.insert(&l.addr, l.line);
            let mut found = Vec::new();
            for &m in rp.modules.values() {
                for &f in &w.modules[m].files {
                    let Some(ast) = &w.files[f].ast else { continue };
                    if w.files[f].test {
                        continue;
                    }
                    for item in &ast.items {
                        if let ItemKind::Strand(s) = &item.kind {
                            if s.name.name == l.strand {
                                found.push((f, s, m));
                            }
                        }
                    }
                }
            }
            let bad = |msg: String| Diag::new("X0481", l.line, 1, msg);
            match found.as_slice() {
                [] => pds.push((r, bad(format!("`listen \"{}\" to {}.{}`：根包里没有线 `{}`", l.addr, l.strand, l.key, l.strand)).hint("listen 只能接根包自己的线（net.md 第 4 节）"))),
                [(f, s, _)] => {
                    let give = s.members.iter().find_map(|m| match &m.kind {
                        MemberKind::Give(g) if g.key.name == l.key => Some(g),
                        _ => None,
                    });
                    match give {
                        None => {
                            let keys: Vec<&str> = s.members.iter().filter_map(|m| if let MemberKind::Give(g) = &m.kind { Some(g.key.name.as_str()) } else { None }).collect();
                            let hint = if keys.is_empty() { format!("`{}` 没有 give；写 `give {}: net.Handler@1`", l.strand, l.key) } else { format!("`{}` give 的键：{}", l.strand, keys.join("、")) };
                            pds.push((r, bad(format!("`listen \"{}\" to {}.{}`：线 `{}` 没有 give 键 `{}`", l.addr, l.strand, l.key, l.strand, l.key)).hint(hint)));
                        }
                        Some(g) if checked.contains(f) => {
                            let t = q.iface_ref(*f, &g.iface);
                            if !is_net(w, &t, "Handler") || g.iface.major != 1 {
                                let what = g.iface.path.iter().map(|i| i.name.as_str()).collect::<Vec<_>>().join(".");
                                pds.push((
                                    r,
                                    bad(format!("`listen \"{}\" to {}.{}`：键 `{}` 提供的是 {what}@{}，不是 net.Handler@1", l.addr, l.strand, l.key, l.key, g.iface.major))
                                        .hint("入站的请求变成 net.Handler@1 的 handle 调用（net.md 第 4 节）"),
                                ));
                            }
                        }
                        Some(_) => {}
                    }
                }
                many => {
                    let mods: Vec<&str> = many.iter().map(|(_, _, m)| w.modules[*m].name.as_str()).collect();
                    pds.push((r, bad(format!("`listen \"{}\" to {}.{}`：根包里有 {} 根线叫 `{}`（模块 {}）", l.addr, l.strand, l.key, many.len(), l.strand, mods.join("、"))).hint("给要接的那根线换个不重复的名字")));
                }
            }
        }
    }
    (fds, pds)
}
