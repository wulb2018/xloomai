//! XIR：X 编译器中端交给后端的中间表示。规范见 `spec/xir.md`。
//!
//! - [`ir`]：数据结构；
//! - [`xtype`]：规范类型文本与数据布局（第 3 节）；
//! - [`text`]：读入文本格式；[`print`]：打印成文本格式（第 9 节）；
//! - [`verify`]：校验（第 10 节）；
//! - [`wire`]：跨机器的接口（remote.md）：接口描述和版本的核对。
//!
//! ```
//! let src = "xir 0.1\nunit \"m.S\"\n\nstrand \"m.S\" @1 {\n    state size 0 align 1\n    weave @w frame 8 align 8\n}\n\n\
//!            func @w(ptr) -> (i32) step {\nb0(v0: ptr):\n    v1 = iconst.i32 0\n    return v1\n}\n";
//! let (unit, diags) = x_xir::check(src);
//! assert!(diags.is_empty());
//! assert_eq!(x_xir::print(&unit), src);
//! ```

/// 目标平台的 C 数据布局。独立于线镜像使用的 xtype。
pub mod c_layout;
pub mod ir;
mod names;
pub mod print;
pub mod text;
pub mod verify;
pub mod wire;
pub mod xtype;

pub use ir::*;
pub use xtype::TypeTable;
pub use x_syntax::Diag;

/// 本库读写的 XIR 版本。
pub const VERSION: &str = "0.1";

/// 读入文本格式，只检查写法。
pub fn parse(src: &str) -> (Unit, Vec<Diag>) {
    text::parse(src)
}

/// 校验一个单元。
pub fn verify(unit: &Unit) -> Vec<Diag> {
    verify::verify(unit)
}

/// 打印成规范的文本格式。
pub fn print(unit: &Unit) -> String {
    print::print(unit)
}

/// 读入并校验。读入时发现错误，就不再做其余的校验（避免连带的错误）。
pub fn check(src: &str) -> (Unit, Vec<Diag>) {
    let (unit, diags) = parse(src);
    if !diags.is_empty() {
        return (unit, diags);
    }
    let diags = verify(&unit);
    (unit, diags)
}

#[cfg(test)]
mod tests {
    /// spec/xir-examples 下的示例都要能通过校验，并且打印后再读入不变。
    #[test]
    fn spec_examples() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../spec/xir-examples");
        let mut n = 0;
        for entry in std::fs::read_dir(&dir).expect("spec/xir-examples 存在") {
            let path = entry.expect("能读目录").path();
            if path.extension().is_none_or(|e| e != "xir") {
                continue;
            }
            n += 1;
            let src = std::fs::read_to_string(&path).expect("能读文件");
            let (unit, diags) = crate::check(&src);
            assert!(diags.is_empty(), "{}: {:?}", path.display(), diags);
            let first = crate::print(&unit);
            let (again, diags) = crate::check(&first);
            assert!(diags.is_empty(), "{}（打印后）: {:?}", path.display(), diags);
            assert_eq!(crate::print(&again), first, "{}", path.display());
        }
        assert!(n >= 3);
    }

    #[test]
    fn abi_fields() {
        let (unit, diags) = crate::parse(
            "xir 0.1\nunit \"m.S\"\niface \"m.I\" @1 {\n    fn f(a: \"I64\") -> \"Unit\" uses pay, fire\n    act g(n: \"String\") -> \"I64\" commutes\n    act h() -> \"Unit\"\n}\n",
        );
        assert!(diags.is_empty(), "{diags:?}");
        let fields: Vec<(String, String, usize)> = unit.ifaces[0].abi_fields().into_iter().map(|f| (f.name, f.ty, f.offset)).collect();
        let want = [
            ("this", "ptr", 0),
            ("f", "fn(a: I64) -> Unit uses pay, fire", 8),
            ("g", "act(n: String) -> I64 commutes", 16),
            ("g.backward", "backward(n: String, result: I64)", 24),
            ("h", "act() -> Unit", 32),
            ("h.backward", "backward()", 40),
        ];
        assert_eq!(fields, want.map(|(a, b, c)| (a.to_string(), b.to_string(), c)));
    }

    /// 换掉自己的两个宿主操作只在 0.2 里有（xir.md 7.6）。
    #[test]
    fn reweave_needs_v2() {
        let src = std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../spec/xir-examples/reweave.xir")).expect("能读文件");
        let (_, diags) = crate::check(&src.replace("xir 0.2", "xir 0.1"));
        assert_eq!(diags.iter().filter(|d| d.code == "X1013").count(), 2, "{diags:?}");
    }

    /// 换掉别的线（xir.md 7.7）：键要是可选的接口依赖，只能写在 0.2 的 step 函数里。
    #[test]
    fn replace_rules() {
        let src = std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../spec/xir-examples/replace.xir")).expect("能读文件");
        let codes = |from: &str, to: &str| -> Vec<&str> {
            assert!(src.contains(from), "{from}");
            crate::check(&src.replace(from, to)).1.iter().map(|d| d.code).collect()
        };
        assert!(codes("xir 0.2", "xir 0.2").is_empty());
        assert!(codes("xir 0.2", "xir 0.1").contains(&"X1013"));
        assert_eq!(codes(" @1 optional", " @1"), ["X1004"]);
        assert_eq!(codes("[worker]", "[worker, worker]"), ["X1004"]);
        assert_eq!(codes("[worker]", "[other]"), ["X1003"]);
        assert_eq!(codes("v5 = padd v0, v4", "v5 = slot 16, 8"), ["X1009"]);
        let (unit, _) = crate::parse(&src);
        assert!(crate::print(&unit).contains("host.replace [worker], v1, v3, v5"));
    }

    /// 插入、拆出线（xir.md 7.8）：只在 0.2 里有，`host.plug` 只能写在 step 函数里。
    #[test]
    fn plug_rules() {
        let src = std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../spec/xir-examples/plug.xir")).expect("能读文件");
        let codes = |from: &str, to: &str| -> Vec<&str> {
            assert!(src.contains(from), "{from}");
            crate::check(&src.replace(from, to)).1.iter().map(|d| d.code).collect()
        };
        assert!(codes("xir 0.2", "xir 0.2").is_empty());
        // 两个 `step call` 函数头，加上 `host.plug`、`host.inserted`。
        assert_eq!(codes("xir 0.2", "xir 0.1").iter().filter(|c| **c == "X1013").count(), 4);
        assert_eq!(codes("[retire, insert]", "[replace]"), ["X1001"]);
        assert_eq!(codes("[retire, insert]", "[]"), ["X1001"]);
        assert_eq!(codes("v5 = padd v0, v4", "v5 = slot 16, 8"), ["X1009"]);
        let (unit, _) = crate::parse(&src);
        assert!(crate::print(&unit).contains("host.plug [retire, insert], v1, v3, v5"));
    }

    /// 一种接口对应几根线（xir.md 7.9）：只在 0.2 里有，写了 `many` 的依赖和别的依赖各用各的操作。
    #[test]
    fn many_rules() {
        let src = std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../spec/xir-examples/many.xir")).expect("能读文件");
        let codes = |from: &str, to: &str| -> Vec<&str> {
            assert!(src.contains(from), "{from}");
            crate::check(&src.replace(from, to)).1.iter().map(|d| d.code).collect()
        };
        assert!(codes("xir 0.2", "xir 0.2").is_empty());
        // 头部的 `many`、四个操作、`step call` 函数头。
        assert_eq!(codes("xir 0.2", "xir 0.1").iter().filter(|c| **c == "X1013").count(), 6);
        assert_eq!(codes("@1 many", "@1"), ["X1004", "X1004"]);
        assert_eq!(codes("@1 many", "@1 optional many"), ["X1011"]);
        assert_eq!(codes("host.many_call parts.count, v5,", "host.call parts.count,"), ["X1004"]);
        assert_eq!(codes("    fn count()", "    act count()"), ["X1004"]);
        assert_eq!(codes("host.many parts", "host.many other"), ["X1003"]);
        assert_eq!(codes("v8, v10", "v8"), ["X1009"]);
        assert_eq!(codes("\n    tool total", "\n    during parts @demo.Main.weave frame 4 align 4\n    tool total"), ["X1011"]);
        let (unit, _) = crate::parse(&src);
        let text = crate::print(&unit);
        assert!(text.contains("host.many_call parts.count, v5, v6, v8, v10") && text.contains("need parts \"demo.Part\" @1 many"), "{text}");
        assert_eq!(crate::print(&crate::parse(&text).0), text);
    }

    /// 字段表（xir.md 6.3a）：只在 0.2 里有，位置要对齐、在状态区里面，名字不重复，类型要在类型表里。
    #[test]
    fn field_lines() {
        let src = |version: &str, fields: &str| {
            format!(
                "xir {version}\nunit \"m.S\"\nstrand \"m.S\" @1 {{\n    state size 16 align 8\n    weave @m.S.weave frame 4 align 4\n{fields}}}\nfunc @m.S.weave(ptr) -> (i32) step {{\nb0(v0: ptr):\n    v1 = iconst.i32 0\n    return v1\n}}\n"
            )
        };
        let codes = |version: &str, fields: &str| -> Vec<&str> { crate::check(&src(version, fields)).1.iter().map(|d| d.code).collect() };
        let two = "    field a \"I64\" at 0\n    field b \"I64\" at 8\n";
        assert_eq!(codes("0.2", two), [""; 0]);
        assert!(codes("0.1", two).contains(&"X1013"));
        assert_eq!(codes("0.2", "    field a \"I64\" at 4\n"), ["X1010"]);
        assert_eq!(codes("0.2", "    field a \"I64\" at 16\n"), ["X1010"]);
        assert_eq!(codes("0.2", &two.replace(" b ", " a ")), ["X1011"]);
        assert_eq!(codes("0.2", "    field a \"m.T\" at 0\n"), ["X1010"]);
        let (unit, _) = crate::parse(&src("0.2", two));
        assert!(crate::print(&unit).contains(two));
    }

    /// 宿主保管的 key（xir.md 6.4）：只在 0.2，只用在要 `std.net` 的 `Http`、`Live`、`Socket` 的线上，名字要合规、不重复。
    #[test]
    fn key_lines() {
        let src = |version: &str, need: &str, keys: &str| {
            format!(
                "xir {version}\nunit \"m.S\"\niface \"std.net.Http\" @1 {{\n    fn get(url: \"String\") -> \"Unit\"\n}}\nstrand \"m.S\" @1 {{\n    state size 0 align 1\n    weave @m.S.weave frame 4 align 4\n{need}{keys}}}\nfunc @m.S.weave(ptr) -> (i32) step {{\nb0(v0: ptr):\n    v1 = iconst.i32 0\n    return v1\n}}\n"
            )
        };
        let http = "    need http \"std.net.Http\" @1\n";
        let codes = |s: &str| crate::check(s).1.iter().map(|d| d.code).collect::<Vec<_>>();
        let good = src("0.2", http, "    key \"model\"\n    key \"open-ai_2\"\n");
        let (unit, diags) = crate::check(&good);
        assert!(diags.is_empty(), "{diags:?}");
        let text = crate::print(&unit);
        assert!(text.contains("    key \"model\"\n    key \"open-ai_2\"\n"), "{text}");
        assert!(codes(&src("0.1", http, "    key \"model\"\n")).contains(&"X1013"));
        assert_eq!(codes(&src("0.2", http, "    key \"model\"\n    key \"model\"\n")), ["X1011"]);
        assert_eq!(codes(&src("0.2", http, "    key \"Model\"\n")), ["X1011"]);
        assert_eq!(codes(&src("0.2", "", "    key \"model\"\n")), ["X1011"]);
        for iface in ["std.net.Live", "std.net.Socket"] {
            assert!(codes(&good.replace("std.net.Http", iface)).is_empty(), "{iface}");
        }
        assert_eq!(codes(&good.replace("std.net.Http", "std.net.Handler")), ["X1011", "X1011"]);
    }

    #[test]
    fn key_names() {
        for ok in ["model", "2nd", "a-b_c", &"a".repeat(64)] {
            assert_eq!(crate::check_key_name(ok), Ok(()), "{ok}");
        }
        for bad in ["", "-a", "_a", "Model", "a b", "模型", "a\u{1}", &"a".repeat(65)] {
            assert!(crate::check_key_name(bad).is_err(), "{bad:?}");
        }
    }

    /// 源码位置（spec/xir.md 13.12）：打印后再读入不变；写错时报规定的错误码；去掉 `at` 仍然合法。
    #[test]
    fn source_positions() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../spec/xir-examples");
        let (mut base, mut old) = (None, None);
        for entry in std::fs::read_dir(&dir).expect("spec/xir-examples 存在") {
            let src = std::fs::read_to_string(entry.expect("能读目录").path()).expect("能读文件").replace("\r\n", "\n");
            if !src.contains("\nb0") {
                continue;
            }
            if src.contains("\nxir 0.2") || src.starts_with("xir 0.2") {
                base.get_or_insert(src);
            } else {
                old.get_or_insert(src);
            }
        }
        let put = |src: &str, decl: &str, at: &str| {
            let unit = src.find("\nunit ").map_or(0, |i| i + 1);
            let line = unit + src[unit..].find('\n').expect("unit 行有结尾") + 1;
            let block = src.find("\nb0").expect("有函数体") + 1;
            let body = block + src[block..].find('\n').expect("块头有结尾") + 1;
            format!("{}{decl}{}{at}{}", &src[..line], &src[line..body], &src[body..])
        };
        let codes = |src: &str| crate::check(src).1.iter().map(|d| d.code.to_string()).collect::<Vec<_>>();
        let base = base.expect("有 0.2 的示例");
        let good = put(&base, "source 0 \"main.x\"\nsource 1 \"std/text.x\"\n", "    at 1 7\n");
        assert_eq!(codes(&good), Vec::<String>::new());
        let text = crate::print(&crate::check(&good).0);
        assert!(text.contains("source 1 \"std/text.x\"") && text.contains("    at 1 7\n"));
        assert_eq!(crate::print(&crate::check(&text).0), text);
        assert_eq!(codes(&good.replace("    at 1 7\n", "")), Vec::<String>::new());
        assert_eq!(codes(&put(&base, "source 0 \"main.x\"\n", "    at 1 7\n")), ["X1003"]);
        assert_eq!(codes(&put(&base, "source 0 \"main.x\"\n", "    at 0 0\n")), ["X1012"]);
        if let Some(old) = old {
            assert!(codes(&put(&old, "source 0 \"main.x\"\n", "    at 0 7\n")).contains(&"X1013".to_string()));
        }
    }
}
