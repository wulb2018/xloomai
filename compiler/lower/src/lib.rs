//! 降级（M3）：类型检查过的 X 程序 → XIR（spec/xir.md）。
//!
//! - 每根线一个单元：线的头部、织入体和 `during` 的状态机、工具和接口的入口，以及它用到的全部函数；
//! - 每个模块一个库单元（spec/xir.md 4.1）：模块里不带泛型参数的函数和 `act`；
//! - 泛型函数按用到的实际类型各生成一份（单态化），只出现在用到它的单元里。
//!
//! 降级不支持的写法报 X1101，生成的代码在那里断线（`fail`）。
//!
//! 选 xir 0.2 时（[`Options::xir`]），会等待的函数、入口和织入体、`during` 体、撤销
//! 编译成可以停下的状态机（spec/xir.md 第 13 节，step.rs），`hold` 写成 host.hold / host.hold_end，
//! 没有状态的线标上 `stateless`。命令行默认用 0.2；这个库的 [`lower`] 和 `Options::default()` 仍产出
//! xir 0.1（等待都是阻塞的），给只接受 ABI v5 的调用方用。

pub mod body;
pub mod build;
pub mod cx;
pub mod effects;
pub mod expr;
pub mod helpers;
pub mod json;
pub mod layout;
pub mod limits;
pub mod moves;
pub mod names;
pub mod rounds;
pub mod steady;
pub mod step;
pub mod tools;
pub mod strand;
pub mod testunit;
mod tree;

use std::collections::{BTreeMap, BTreeSet};

use x_sema::check::{Ctx, Query};
use x_sema::load::FileId;
use x_sema::Program;
use x_syntax::ast::ItemKind;
use x_syntax::Diag;
use x_xir::Unit;

use crate::cx::{Cx, Job};
use crate::layout::Types;

/// 降级生成的代码用到的固定辅助函数（XIR 文本）。
pub const RT: &str = include_str!("rt.xir");

/// 降级的结果。
#[derive(Default)]
pub struct Lowered {
    pub units: Vec<Unit>,
    /// 降级的诊断（X1101）：所在的文件和诊断。
    pub diags: Vec<(FileId, Diag)>,
    /// 有 `act` 的线（单元名），`x test` 要比较的字段（testing.md 5.1）。只有给测试用时才有。
    pub acts: BTreeMap<String, x_sema::undo::ActFields>,
    /// 生成的 XIR 没有通过校验（这是降级的缺陷）：单元名和校验的诊断。
    pub invalid: Vec<(String, Vec<Diag>)>,
}

/// 降级的选项。
#[derive(Debug, Clone, Copy, Default)]
pub struct Options {
    /// 产出的 XIR 版本。
    pub xir: x_xir::Version,
    /// 给 `x test` 用：再降级测试文件里的线（假的提供方），并为每个有测试的模块生成测试单元
    /// `模块.tests`（xir.md 第 14 节）。测试单元只有 xir 0.2，选 0.1 时不生成。
    pub tests: bool,
}

/// 调用 `step local` 函数时分配的帧：被调用的函数降级完以后才知道大小，最后填上。
fn fix_frames(cx: &mut Cx) {
    let frames: std::collections::HashMap<String, x_xir::Frame> = cx
        .unit
        .funcs
        .iter()
        .filter_map(|f| match &f.kind {
            x_xir::FuncKind::StepWith(s) => s.frame.map(|fr| (f.name.clone(), fr)),
            _ => None,
        })
        .collect();
    for (caller, v, callee) in std::mem::take(&mut cx.frame_fixups) {
        // 被调用的函数总是由同一个单元降级（`want` 排进队列）；找不到是降级的缺陷。
        let size = frames.get(&callee).unwrap_or_else(|| panic!("bug in lowering: the step local function {callee}, called by {caller}, is not in the unit")).size.max(8);
        let Some(f) = cx.unit.funcs.iter_mut().find(|f| f.name == caller) else { continue };
        for inst in f.blocks.iter_mut().flat_map(|b| b.insts.iter_mut()) {
            if inst.results == [v] {
                if let x_xir::Op::Iconst { value, .. } = &mut inst.op {
                    *value = i128::from(size);
                }
            }
        }
    }
}

/// 一根线一个单元。
fn finish_strand(cx: Cx, s: &x_syntax::ast::Strand, out: &mut Lowered) {
    if let Some(a) = cx.typed.act_fields.get(&x_sema::typed::key(s)).filter(|_| cx.tests) {
        out.acts.insert(cx.unit.name.clone(), a.clone());
    }
    finish(cx, out);
}

fn finish(mut cx: Cx, out: &mut Lowered) {
    fix_frames(&mut cx);
    let Cx { mut unit, diags, loops, entries, .. } = cx;
    rounds::tidy(&mut unit, &loops, &entries);
    let errs = x_xir::verify(&unit);
    if !errs.is_empty() {
        out.invalid.push((unit.name.clone(), errs));
    }
    out.diags.extend(diags);
    out.units.push(unit);
}

/// 降级命令行选中的文件。程序要先通过类型检查（`p.report` 没有错误）。
/// 两个模块的全名转写后相同（例如单文件模块 `a-b` 和 `a_2d_b`）时，XIR 里的单元名、类型名、函数名都会重复，
/// 生成的文件也会互相覆盖。这时报 X1102，一个单元也不生成（spec/xir.md 3.4）。
fn name_clash(w: &x_sema::load::World, out: &mut Lowered) -> bool {
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    for (m, md) in w.modules.iter().enumerate() {
        let s = crate::layout::sym(&md.name);
        let Some(&first) = seen.get(&s) else {
            seen.insert(s, m);
            continue;
        };
        let other = &w.modules[first].name;
        for (this, that) in [(m, other.as_str()), (first, md.name.as_str())] {
            if let Some(&f) = w.modules[this].files.first() {
                let msg = format!("modules `{}` and `{that}` both become `{s}`, so names in the XIR would clash", w.modules[this].name);
                out.diags.push((
                    f,
                    Diag::new("X1102", 1, 1, msg).hint("rename one of the modules (for example, leave out the `-`), or do not compile them together (spec/xir.md 3.4)"),
                ));
            }
        }
    }
    !out.diags.is_empty()
}

pub fn lower(p: &Program) -> Lowered {
    lower_with(p, Options::default())
}

/// 按选项降级（见 [`lower`]）。
/// 根包依赖的包（直接和间接的、本身不是根包的）里要一起编译的文件：检查通过的、不是测试文件的。
/// 命令行选中的文件不在里面。
pub fn dep_files(p: &Program) -> Vec<FileId> {
    let w = &p.world;
    let mut roots = std::collections::BTreeSet::new();
    for &f in &p.selected {
        if let Some(pk) = w.modules[w.files[f].module].pkg.filter(|&pk| w.packages[pk].is_root) {
            roots.insert(pk);
        }
    }
    let mut deps = std::collections::BTreeSet::new();
    for r in roots {
        deps.extend(x_sema::netperm::closure(w, r).into_keys().filter(|&d| !w.packages[d].is_root));
    }
    let mut out = Vec::new();
    for d in deps {
        let mut mods: Vec<usize> = w.packages[d].modules.values().copied().collect();
        mods.sort_unstable();
        for m in mods {
            if p.tables.get(m).is_none_or(|t| t.is_none()) {
                continue;
            }
            for &f in &w.modules[m].files {
                if w.files[f].ast.is_some() && !w.files[f].test && !p.selected.contains(&f) {
                    out.push(f);
                }
            }
        }
    }
    out
}

pub fn lower_with(p: &Program, opts: Options) -> Lowered {
    let v2 = opts.xir == x_xir::Version::V0_2;
    let start = |cx: &mut Cx| {
        cx.v2 = v2;
        cx.tests = opts.tests && v2;
        cx.unit.version = opts.xir;
    };
    let w = &p.world;
    let ctx = Ctx::new(w, &p.tables);
    let mut out = Lowered::default();
    if name_clash(w, &mut out) {
        return out;
    }
    let mut by_mod: BTreeMap<usize, Vec<FileId>> = BTreeMap::new();
    let mut tests_by_mod: BTreeMap<usize, Vec<FileId>> = BTreeMap::new();
    for &f in &p.selected {
        let file = &w.files[f];
        if file.ast.is_none() || p.tables.get(file.module).is_none_or(|t| t.is_none()) {
            continue;
        }
        if file.test {
            if opts.tests && v2 {
                tests_by_mod.entry(file.module).or_default().push(f);
                by_mod.entry(file.module).or_default();
            }
            continue;
        }
        by_mod.entry(file.module).or_default().push(f);
    }
    // 根包依赖的包也一起降级：它们的线是这个程序的一部分，网络范围由根包授予（net.md 第 3 节），
    // 只有从根包降级才知道。
    for f in dep_files(p) {
        by_mod.entry(w.files[f].module).or_default().push(f);
    }
    for (m, files) in by_mod {
        // 库单元：模块里不带泛型参数的函数和 act。单元名是转写过的模块全名（spec/xir.md 3.4）。
        let name = crate::layout::sym(&w.modules[m].name);
        let mut cx = Cx::new(w, &p.typed, Types::new(Query::new(&ctx)), &name, true);
        start(&mut cx);
        for &f in &files {
            let Some(ast) = &w.files[f].ast else { continue };
            for (i, item) in ast.items.iter().enumerate() {
                let is_act = match &item.kind {
                    ItemKind::Fn(_) => false,
                    ItemKind::Act(_) => true,
                    _ => continue,
                };
                if !cx.tys.q.item_sig(f, i).generics.is_empty() {
                    continue;
                }
                cx.file = f;
                let job = Job::Item { file: f, item: i, targs: Vec::new() };
                if cx.may_wait(&job) {
                    cx.want(Job::ItemStep { file: f, item: i, targs: Vec::new() });
                }
                cx.want(job);
                if is_act {
                    let bwd = Job::ItemBwd { file: f, item: i, targs: Vec::new() };
                    if cx.may_wait(&bwd) {
                        cx.want(Job::ItemBwdStep { file: f, item: i, targs: Vec::new() });
                    }
                    cx.want(bwd);
                }
            }
        }
        if !cx.queue.is_empty() {
            strand::drain(&mut cx);
            finish(cx, &mut out);
        }
        // 每根线一个单元；测试时也包括测试文件里的线（假的提供方，testing.md 3.1）。
        let tests = tests_by_mod.get(&m).cloned().unwrap_or_default();
        for &f in files.iter().chain(&tests) {
            let Some(ast) = &w.files[f].ast else { continue };
            for item in &ast.items {
                let ItemKind::Strand(s) = &item.kind else { continue };
                let full = format!("{name}.{}", s.name.name);
                let mut cx = Cx::new(w, &p.typed, Types::new(Query::new(&ctx)), &full, false);
                start(&mut cx);
                strand::lower_strand(&mut cx, f, s);
                finish_strand(cx, s, &mut out);
            }
        }
        // 测试单元。
        if !tests.is_empty() {
            let mut cx = Cx::new(w, &p.typed, Types::new(Query::new(&ctx)), &format!("{name}.tests"), false);
            start(&mut cx);
            testunit::lower_tests(&mut cx, &tests);
            finish(cx, &mut out);
        }
    }
    // 测试织入的、上面没有编译的线：标准库里现成的假的提供方（testing.md 4.1）。用到哪根才编译哪根。
    let woven: BTreeSet<&str> = out.units.iter().flat_map(|u| &u.targets).map(|t| t.strand.as_str()).collect();
    let missing: BTreeSet<String> = woven.into_iter().filter(|s| !out.units.iter().any(|u| u.name == *s)).map(String::from).collect();
    for (f, file) in w.files.iter().enumerate() {
        if missing.is_empty() || file.test || p.tables.get(file.module).is_none_or(|t| t.is_none()) {
            continue;
        }
        let Some(ast) = &file.ast else { continue };
        for item in &ast.items {
            let ItemKind::Strand(s) = &item.kind else { continue };
            let full = format!("{}.{}", crate::layout::sym(&w.modules[file.module].name), s.name.name);
            if missing.contains(&full) {
                let mut cx = Cx::new(w, &p.typed, Types::new(Query::new(&ctx)), &full, false);
                start(&mut cx);
                strand::lower_strand(&mut cx, f, s);
                finish_strand(cx, s, &mut out);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    /// spec/examples 下的每个示例都能降级，生成的单元都通过 XIR 校验，打印后再读入不变；
    /// 降级报的诊断只能是 X1101（标准库、`reweave` 等还没有实现的部分）。
    #[test]
    fn spec_examples() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../spec/examples");
        let mut entries: Vec<_> = std::fs::read_dir(&dir).expect("spec/examples 存在").map(|e| e.expect("能读目录").path()).collect();
        entries.sort();
        let mut units = 0;
        for path in entries {
            let p = path.to_string_lossy().to_string();
            let prog = x_sema::load_program(&[&p]).expect("能读入");
            assert!(prog.report.diags.is_empty(), "{p}: 检查有错误");
            let l = crate::lower(&prog);
            assert!(l.invalid.is_empty(), "{p}: 生成的 XIR 没有通过校验：{:?}", l.invalid);
            for (_, d) in &l.diags {
                assert_eq!(d.code, crate::cx::UNSUPPORTED, "{p}: {}", d.message);
            }
            for u in &l.units {
                let text = x_xir::print(u);
                let (again, diags) = x_xir::check(&text);
                assert!(diags.is_empty(), "{p} {}（打印后）: {diags:?}", u.name);
                assert_eq!(x_xir::print(&again), text, "{p} {}", u.name);
                units += 1;
            }
        }
        assert!(units >= 10);
    }

    /// `remote` 接口（spec/remote.md）：0.2 的单元里写 `remote`，双方的单元取出的接口描述相同，
    /// 就是 spec/xir-examples/search_decl.xir；0.1 里不写。
    #[test]
    fn remote_iface() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../spec");
        let p = dir.join("examples/acme_search").to_string_lossy().to_string();
        let prog = x_sema::load_program(&[&p]).expect("能读入");
        assert!(prog.report.diags.is_empty());
        let want = std::fs::read_to_string(dir.join("xir-examples/search_decl.xir")).expect("能读入").replace("\r\n", "\n");
        let l = crate::lower_with(&prog, crate::Options { xir: x_xir::Version::V0_2, ..Default::default() });
        assert_eq!(l.units.len(), 2);
        for u in &l.units {
            let d = x_xir::wire::Decl::of(u, "acme_search.Search").expect("能取出描述");
            assert_eq!(d.text(), want, "{}", u.name);
            let again = x_xir::wire::Decl::parse(&d.text()).expect("能读回");
            assert_eq!(x_xir::wire::compatible(&again, &d), Ok(()));
        }
        assert!(crate::lower(&prog).units.iter().all(|u| u.ifaces.iter().all(|i| !i.remote)));
    }

    /// 换掉别的线（types.md 8.7）能写的地方都能降级：没人调用的 `fn`、隔一层调用的 `fn`、循环、`apply`。
    /// `fn` 的普通版本里没有 `host.replace`（xir.md 12.6），0.1 报 X1101。
    #[test]
    fn replace_everywhere() {
        const SRC: &str = r#"/// 干活。
interface W @1 {
    fn run() -> I64
}
/// 主控。
strand Main @1 {
    need worker: W@1 optional
    need other: W@1 optional
    fn unused(p: String) uses reweave {
        const r = reweave {
            replace worker with p
        }
        log("\{r}")
    }
    fn swap(ps: List[String]) uses reweave {
        for p in ps {
            const r = reweave {
                replace worker with p
                replace other with "\{p}2"
            }
            log("\{r}")
        }
    }
    /// 直接换。
    /// p: 路径
    tool go(p: String) uses reweave {
        swap([p])
    }
    /// 先看再换。
    /// p: 路径
    tool plan(p: String) -> Preview[String] uses reweave {
        draft {
            return p
        }
        apply(q) {
            const r = reweave {
                replace other with q
            }
            log("\{r}")
        }
    }
}
"#;
        let path = x_sema::abs_path(&std::env::temp_dir().join("x-lower-replace.x"));
        let overlay = std::collections::HashMap::from([(path.clone(), SRC.to_string())]);
        let prog = x_sema::load_program_overlay(&[path.to_str().expect("路径是 UTF-8")], overlay).expect("能读入");
        assert!(prog.report.diags.is_empty(), "{:?}", prog.report.diags);

        let l = crate::lower_with(&prog, crate::Options { xir: x_xir::Version::V0_2, ..Default::default() });
        assert!(l.diags.is_empty() && l.invalid.is_empty(), "{:?} {:?}", l.diags, l.invalid);
        let text: String = l.units.iter().map(x_xir::print).collect();
        assert_eq!(text.matches("host.replace [worker, other]").count(), 1, "{text}");
        assert_eq!(text.matches("host.replace [other]").count(), 1, "{text}");
        for f in text.split("\nfunc ").filter(|f| f.contains("host.replace")) {
            assert!(f.lines().next().is_some_and(|h| h.contains(" step ")), "{f}");
        }

        let old = crate::lower(&prog);
        assert!(!old.diags.is_empty() && old.diags.iter().all(|(_, d)| d.code == crate::cx::UNSUPPORTED));
    }

    /// 用了标准库的原生函数而报错时，位置是调用的地方，不是标准库里声明的行号。
    #[test]
    fn unsupported_points_at_the_call() {
        const SRC: &str = "use std.upgrade\n\n/// 应用。\nstrand App @1 {\n    /// 装了哪些。\n    tool installed() -> List[String] {\n        return upgrade.inserted()\n    }\n\n    /// 换。\n    tool swap() -> Result[Unit, upgrade.Refused] uses reweave {\n        return reweave {\n            replace self with \"a.xs\"\n        }\n    }\n}\n";
        let path = x_sema::abs_path(&std::env::temp_dir().join("x-lower-inserted.x"));
        let overlay = std::collections::HashMap::from([(path.clone(), SRC.to_string())]);
        let prog = x_sema::load_program_overlay(&[path.to_str().expect("路径是 UTF-8")], overlay).expect("能读入");
        assert!(prog.report.diags.is_empty(), "{:?}", prog.report.diags);
        let found: Vec<_> = crate::lower(&prog).diags.iter().map(|(f, d)| (f.clone(), d.line, d.message.clone())).collect();
        assert_eq!(found.len(), 2, "{found:?}");
        assert!(found[0].1 == 7 && found[0].2.contains("listing inserted plugins"), "{found:?}");
        assert!(found[1].1 == 13 && found[1].2.contains("replacing the strand itself"), "{found:?}");
        assert!(found.iter().all(|(f, ..)| prog.world.files[*f].path.ends_with("x-lower-inserted.x")), "{found:?}");
    }

    /// 遍历 `many` 的依赖（xir.md 7.9）：名单在每一条离开循环的路上都松开，`return`、`?`、`require` 也一样；
    /// `continue`、`break` 不多松；`together` 的分支调用的是外面取到的那根线。
    #[test]
    fn many_loops() {
        const SRC: &str = r#"/// f
interface F @1 {
    fn name() -> String
    fn load(at: I64) -> Result[I64, String]
}
/// s
strand Main @1 {
    need fs: F@1 many
    /// f
    give mine: F@1 many
    fn name() -> String {
        return "main"
    }
    fn load(at: I64) -> Result[I64, String] {
        return ok(at)
    }
    weave {
        provide mine = self
    }
    /// 名字。
    tool names() -> List[String] {
        var out: List[String] = []
        for f in fs {
            const n = f.name()
            if n == "" {
                continue
            }
            if n == "last" {
                break
            }
            out.push(n)
        }
        return out
    }
    /// 第一个能读的。
    tool first(at: I64) -> Result[I64, String] {
        for f in fs {
            for g in fs {
                const both = together {
                    a: f.name()
                    b: g.name()
                }
                if both.a == both.b {
                    return ok(f.load(at)?)
                }
            }
        }
        return err("none")
    }
    /// 都要能读。
    tool all() -> Bool {
        var good = true
        trial {
            for f in fs {
                require f.load(1).is_ok()
            }
        } otherwise {
            set good = false
        }
        return good
    }
}
"#;
        let path = x_sema::abs_path(&std::env::temp_dir().join("manyloops.x"));
        let overlay = std::collections::HashMap::from([(path.clone(), SRC.to_string())]);
        let prog = x_sema::load_program_overlay(&[path.to_str().expect("路径是 UTF-8")], overlay).expect("能读入");
        assert!(prog.report.diags.is_empty(), "{:?}", prog.report.diags);

        let l = crate::lower_with(&prog, crate::Options { xir: x_xir::Version::V0_2, ..Default::default() });
        assert!(l.diags.is_empty() && l.invalid.is_empty(), "{:?} {:?}", l.diags, l.invalid);
        let text: String = l.units.iter().map(x_xir::print).collect();
        assert!(text.contains("need fs \"manyloops.F\" @1 many") && text.contains("give mine \"manyloops.F\" @1 many"), "{text}");
        assert!(!text.contains("host.call "), "{text}");
        let ops = |tool: &str| {
            let f = text.split("\nfunc ").find(|f| f.starts_with(&format!("@manyloops.Main.{tool}.step("))).unwrap_or_else(|| panic!("{tool}: {text}"));
            (f.matches("host.many fs").count(), f.matches("host.many_end").count())
        };
        // 一个循环：正常做完、`break` 都到同一个出口。
        assert_eq!(ops("names"), (1, 1), "{text}");
        // 两层循环各自的出口，加上 `return`、`?`、`together` 传出错误时各松两层。
        assert_eq!(ops("first"), (2, 8), "{text}");
        // `require` 失败时先松开，再去撤回。
        assert_eq!(ops("all"), (1, 2), "{text}");

        let old = crate::lower(&prog);
        assert!(!old.diags.is_empty() && old.diags.iter().all(|(_, d)| d.code == crate::cx::UNSUPPORTED) && old.invalid.is_empty(), "{:?}", old.invalid);
    }

    /// 按 xir 0.2 降级 spec/examples：生成的单元都通过校验、打印后再读入不变；会等待的代码确实编译成了状态机。
    #[test]
    fn spec_examples_v2() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../spec/examples");
        let mut entries: Vec<_> = std::fs::read_dir(&dir).expect("spec/examples 存在").map(|e| e.expect("能读目录").path()).collect();
        entries.sort();
        let opts = crate::Options { xir: x_xir::Version::V0_2, ..Default::default() };
        let mut purposes = std::collections::BTreeSet::new();
        for path in entries {
            let p = path.to_string_lossy().to_string();
            let prog = x_sema::load_program(&[&p]).expect("能读入");
            let l = crate::lower_with(&prog, opts);
            assert!(l.invalid.is_empty(), "{p}: 生成的 XIR 没有通过校验：{:?}", l.invalid);
            for u in &l.units {
                assert_eq!(u.version, x_xir::Version::V0_2);
                for f in &u.funcs {
                    if let x_xir::FuncKind::StepWith(s) = &f.kind {
                        assert!(s.frame.is_some(), "{} 没有写帧", f.name);
                        purposes.insert(format!("{:?}", s.purpose));
                    }
                }
                let text = x_xir::print(u);
                let (again, diags) = x_xir::check(&text);
                assert!(diags.is_empty(), "{p} {}（打印后）: {diags:?}", u.name);
                assert_eq!(x_xir::print(&again), text, "{p} {}", u.name);
            }
        }
        for want in ["Scope", "Call", "Local", "Branch", "Body"] {
            assert!(purposes.contains(want), "示例里没有生成 step {want}：{purposes:?}");
        }
    }

    /// 模块名里不能进符号名的字符被转写，转写后的名字 XIR 能读回来。
    #[test]
    fn symbol_names() {
        assert_eq!(crate::layout::sym("geometry.stack"), "geometry.stack");
        assert_eq!(crate::layout::sym("005-case"), "005_2d_case");
        assert_eq!(crate::layout::sym("图"), "_56fe_");
        let text = format!("xir 0.1\nunit \"m\" library\nfunc @{}.f() -> () {{\nb0:\n    return\n}}\n", crate::layout::sym("005-case"));
        let (_, d) = x_xir::check(&text);
        assert!(d.is_empty(), "{d:?}");
    }

    /// rt.xir 本身是合法的库单元。
    #[test]
    fn rt_is_valid() {
        let (u, d) = x_xir::check(crate::RT);
        assert!(d.is_empty(), "{d:?}");
        assert!(u.library);
    }

    /// Relight 的工具说明（spec/agent.md 第 1 节的例子）：参数的范围、说明、签名、草稿、效应。
    #[test]
    fn tools_relight() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../spec/examples/photo_tools");
        let p = x_sema::load_program(&[dir.to_str().expect("路径")]).expect("能读入");
        assert!(p.report.diags.is_empty(), "{:?}", p.report.diags);
        let st = crate::tools::describe(&p);
        let r = st.iter().find(|s| s.unit == "photo_tools.relight.Relight").expect("有 Relight");
        for want in [
            "\"name\": \"brighten\"",
            "\"minimum\": 1",
            "\"maximum\": 128",
            "\"description\": \"提亮多少级\"",
            "\"description\": \"给画布提亮。\\n\\n模型先看预览，经许可才写回。\"",
            "\"preview\": true",
            "\"effects\": [\"fire\"]",
            "\"signature\": \"(by: U8) -> Preview[acme_canvas.Snapshot[acme_canvas.Gray8]]\"",
        ] {
            assert!(r.json.contains(want), "缺少 {want}：\n{}", r.json);
        }
        let doc = crate::tools::document(&st);
        assert!(doc.starts_with("{\n  \"strands\": [") && doc.ends_with("  ]\n}\n"), "{doc}");
    }

    /// 宿主保管的 key（net.md 3.1）：要联网的线带着包可以用的 key；只有 xir 0.2 有。
    #[test]
    fn key_lines() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../spec/examples/ask_model");
        let p = x_sema::load_program(&[dir.to_str().expect("路径")]).expect("能读入");
        assert!(p.report.diags.is_empty(), "{:?}", p.report.diags);
        let keys = |xir| {
            let l = super::lower_with(&p, super::Options { xir, ..Default::default() });
            assert!(l.diags.is_empty() && l.invalid.is_empty(), "{:?}", l.diags);
            let s = l.units.iter().find(|u| u.name == "ask_model.Model").and_then(|u| u.strand.clone()).expect("有这根线");
            s.keys.into_iter().map(|k| k.name).collect::<Vec<_>>()
        };
        assert_eq!(keys(x_xir::Version::V0_2), ["model"]);
        assert!(keys(x_xir::Version::V0_1).is_empty());
    }

    /// `fire f()?` 的结果要交给补偿：补偿的闭包深复制 `it`，不能当成没有内容的值（以前漏记了 `f()?` 的类型）。
    #[test]
    fn tried_fire_result_reaches_compensate() {
        const SRC: &str = r#"
/// 付款。
interface Pay @1 {
    /// 付。
    fn charge(n: I64) -> Result[String, String] uses fire
    /// 退。
    fn refund(id: String) uses fire
}

/// 店。
strand Shop @1 {
    need bank: Pay@1

    /// 先后做。
    tool one(n: I64) -> Result[String, String] uses fire {
        const id = fire bank.charge(n)?
            compensate bank.refund(id: it)
        return ok(id)
    }

    /// 同时做。
    tool both(n: I64) -> Result[String, String] uses fire {
        const r = together {
            a: fire bank.charge(n)?
                compensate bank.refund(id: it)
            b: n + 1
        }
        return ok(r.a)
    }
}
"#;
        let path = x_sema::abs_path(&std::env::temp_dir().join("x-lower-fire.x"));
        let overlay = std::collections::HashMap::from([(path.clone(), SRC.to_string())]);
        let prog = x_sema::load_program_overlay(&[path.to_str().expect("路径是 UTF-8")], overlay).expect("能读入");
        assert!(prog.report.diags.is_empty(), "{:?}", prog.report.diags);
        for xir in [x_xir::Version::V0_1, x_xir::Version::V0_2] {
            let l = super::lower_with(&prog, super::Options { xir, ..Default::default() });
            assert!(l.diags.is_empty() && l.invalid.is_empty(), "{:?} {:?}", l.diags, l.invalid);
            let text: String = l.units.iter().map(x_xir::print).collect();
            let undo: Vec<&str> = text.split("\nfunc ").filter(|f| f.contains("host.undo ")).collect();
            assert_eq!(undo.len(), 2, "{text}");
            for f in undo {
                assert!(f.split("host.undo ").next().is_some_and(|before| before.contains("call @x.clone.String_")), "登记补偿之前没有复制结果：{f}");
            }
        }
    }

    /// 网络（net.md 第 3、4、6 节）：联网的线带着包的范围，listen 接到的线带着地址和键；只有 xir 0.2 有。
    #[test]
    fn net_and_listen_lines() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../spec/examples/weather");
        let p = x_sema::load_program(&[dir.to_str().expect("路径")]).expect("能读入");
        assert!(p.report.diags.is_empty(), "{:?}", p.report.diags);
        let l = super::lower_with(&p, super::Options { xir: x_xir::Version::V0_2, ..Default::default() });
        let strand = |n: &str| l.units.iter().find(|u| u.name == n).and_then(|u| u.strand.clone()).expect(n);
        let w = strand("weather.Weather");
        assert_eq!(w.nets.iter().map(|n| n.pattern.as_str()).collect::<Vec<_>>(), ["api.example.com:443"]);
        assert!(w.listens.is_empty());
        let a = strand("weather.Api");
        assert!(a.nets.is_empty());
        assert_eq!(a.listens.iter().map(|l| (l.addr.as_str(), l.key.as_str())).collect::<Vec<_>>(), [(":8080", "web")]);
        let old = super::lower_with(&p, super::Options { xir: x_xir::Version::V0_1, ..Default::default() });
        assert!(old.units.iter().filter_map(|u| u.strand.as_ref()).all(|s| s.nets.is_empty() && s.listens.is_empty()));
    }
}
