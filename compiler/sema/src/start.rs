//! 命令行程序从哪里开始（spec/run.md 第 3 节）：`x.pack` 的 `start 线名.工具`。
//!
//! 只看根包的；依赖里的不起作用，也不提醒。写错报 X0484，报在 `start` 那一行。

use x_syntax::ast::{ItemKind, MemberKind, Strand};
use x_syntax::Diag;

use crate::check::Query;
use crate::load::{FileId, ModId, PkgId, World};
use crate::ty::{IntK, Ty};

/// 包 `p` 里叫 `name` 的线，测试文件里的不算。
pub fn strands<'w>(w: &'w World, p: PkgId, name: &str) -> Vec<(FileId, &'w Strand, ModId)> {
    let mut found = Vec::new();
    for &m in w.packages[p].modules.values() {
        for &f in &w.modules[m].files {
            let Some(ast) = w.files[f].ast.as_ref().filter(|_| !w.files[f].test) else { continue };
            for item in &ast.items {
                if let ItemKind::Strand(s) = &item.kind {
                    if s.name.name == name {
                        found.push((f, s, m));
                    }
                }
            }
        }
    }
    found.sort_by(|a, b| w.modules[a.2].name.cmp(&w.modules[b.2].name));
    found
}

/// 程序从哪里开始：线所在的模块、线名、工具名。`x run` 用它；已经检查过，没有错误。
pub fn target(w: &World) -> Option<(&str, &str, &str)> {
    w.packages.iter().enumerate().filter(|(_, pk)| pk.is_root).find_map(|(p, pk)| {
        let s = pk.start.as_ref()?;
        let (_, _, m) = *strands(w, p, &s.strand).first()?;
        Some((w.modules[m].name.as_str(), s.strand.as_str(), s.tool.as_str()))
    })
}

pub fn check(w: &World, q: &mut Query, checked: &[FileId]) -> Vec<(PkgId, Diag)> {
    let mut out = Vec::new();
    for (p, pk) in w.packages.iter().enumerate().filter(|(_, pk)| pk.is_root) {
        let Some(start) = &pk.start else { continue };
        let (strand, tool) = (&start.strand, &start.tool);
        let mut bad = |msg: String, hint: String| out.push((p, Diag::new("X0484", start.line, 1, msg).hint(hint)));
        let found = strands(w, p, strand);
        let (f, s) = match found[..] {
            [(f, s, _)] => (f, s),
            [] => {
                bad(format!("`start {strand}.{tool}`: this package has no strand named `{strand}`"), "name a strand of this package, not of a dependency".into());
                continue;
            }
            _ => {
                let mods: Vec<&str> = found.iter().map(|(_, _, m)| w.modules[*m].name.as_str()).collect();
                bad(format!("`start {strand}.{tool}`: this package has {} strands named `{strand}`, in modules {}", found.len(), mods.join(", ")), "give the one to start a name of its own".into());
                continue;
            }
        };
        let tools = || s.members.iter().filter_map(|m| if let MemberKind::Tool(t) = &m.kind { Some((m, &t.name.name)) } else { None });
        let Some((member, _)) = tools().find(|(_, n)| *n == tool) else {
            let names: Vec<String> = tools().map(|(_, n)| format!("`{n}`")).collect();
            let hint = if names.is_empty() { format!("add `tool {tool}(args: List[String]) -> I64` to `{strand}`") } else { format!("the tools of `{strand}` are {}", names.join(", ")) };
            bad(format!("`start {strand}.{tool}`: strand `{strand}` has no tool named `{tool}`"), hint);
            continue;
        };
        // 这个文件自己有错、没有做过类型检查时，签名不可靠，先改那些错误。
        if !checked.contains(&f) {
            continue;
        }
        let sig = q.member_sig(f, &member.kind);
        let known = |t: &Ty| !matches!(t, Ty::Unknown);
        if sig.params.iter().all(|(_, t)| known(t)) && !matches!(&sig.params[..], [(_, Ty::List(t))] if **t == Ty::Str) {
            let has: Vec<String> = sig.params.iter().map(|(n, t)| format!("{n}: {t}")).collect();
            bad(
                format!("`start {strand}.{tool}`: the tool must take exactly one `List[String]`, but it takes ({})", has.join(", ")),
                format!("write `tool {tool}(args: List[String])`; the parameter can have any name"),
            );
            continue;
        }
        let code = |t: &Ty| matches!(t, Ty::Unit | Ty::Int(IntK::I64) | Ty::Unknown);
        let fits = match &sig.ret {
            Ty::Res(t, _) => code(t),
            t => code(t),
        };
        if !fits {
            bad(
                format!("`start {strand}.{tool}`: the tool returns `{}`, which is not an exit code", sig.ret),
                "return nothing, `I64`, `Result[Unit, E]` or `Result[I64, E]`".into(),
            );
        }
    }
    out
}
