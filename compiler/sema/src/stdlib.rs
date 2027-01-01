//! 标准库里用 X 写的部分（spec/std.md 第 1 节）：源码在仓库的 `std/x/`，编进编译器，不用另外安装。

/// 已经写成的标准库模块：`std.名字` → 源码。
pub const SOURCES: &[(&str, &str)] = &[
    ("bigint", include_str!("../../../std/x/bigint.x")),
    ("args", include_str!("../../../std/x/args.x")),
    ("cli", include_str!("../../../std/x/cli.x")),
    ("decimal", include_str!("../../../std/x/decimal.x")),
    ("collections", include_str!("../../../std/x/collections.x")),
    ("csv", include_str!("../../../std/x/csv.x")),
    ("date", include_str!("../../../std/x/date.x")),
    ("encode", include_str!("../../../std/x/encode.x")),
    ("fs", include_str!("../../../std/x/fs.x")),
    ("hash", include_str!("../../../std/x/hash.x")),
    ("io", include_str!("../../../std/x/io.x")),
    ("ipc", include_str!("../../../std/x/ipc.x")),
    ("voice", include_str!("../../../std/x/voice.x")),
    ("release", include_str!("../../../std/x/release.x")),
    ("slots", include_str!("../../../std/x/slots.x")),
    ("admin", include_str!("../../../std/x/admin.x")),
    ("devices", include_str!("../../../std/x/devices.x")),
    ("graphics", include_str!("../../../std/x/graphics.x")),
    ("media", include_str!("../../../std/x/media.x")),
    ("vault", include_str!("../../../std/x/vault.x")),
    ("web", include_str!("../../../std/x/web.x")),
    ("gui", include_str!("../../../std/x/gui.x")),
    ("jobs", include_str!("../../../std/x/jobs.x")),
    ("json", include_str!("../../../std/x/json.x")),
    ("math", include_str!("../../../std/x/math.x")),
    ("net", include_str!("../../../std/x/net.x")),
    ("os", include_str!("../../../std/x/os.x")),
    ("process", include_str!("../../../std/x/process.x")),
    ("project", include_str!("../../../std/x/project.x")),
    ("random", include_str!("../../../std/x/random.x")),
    ("system", include_str!("../../../std/x/system.x")),
    ("text", include_str!("../../../std/x/text.x")),
    ("testing", include_str!("../../../std/x/testing.x")),
    ("time", include_str!("../../../std/x/time.x")),
    ("upgrade", include_str!("../../../std/x/upgrade.x")),
    ("window", include_str!("../../../std/x/window.x")),
];

/// 预置类型的方法里用 X 写的那一部分：总是读入，不能 `use`。
pub const METHODS: &str = "methods";

pub fn source(name: &str) -> Option<&'static str> {
    if name == METHODS {
        return Some(include_str!("../../../std/x/methods.x"));
    }
    SOURCES.iter().find(|(n, _)| *n == name).map(|(_, s)| *s)
}

/// 标准库文件在 `World` 里的路径：不是磁盘上的路径，不会被 `x check <目录>` 选中。
pub fn path(name: &str) -> std::path::PathBuf {
    std::path::PathBuf::from(format!("<std>/{name}.x"))
}

#[cfg(test)]
mod tests {
    /// 提示里列出的模块和这里的表是同一批。
    #[test]
    fn hints_list_every_module() {
        let mut listed = crate::prelude::STD_MODULES.to_vec();
        listed.sort_unstable();
        let mut have: Vec<&str> = super::SOURCES.iter().map(|(n, _)| *n).collect();
        have.sort_unstable();
        assert_eq!(listed, have);
    }

    /// 标准库的每个模块都能读入，并且自身没有任何诊断（有的话 `x check` 也会报出来，见 lib.rs）。
    #[test]
    fn std_sources_are_clean() {
        let dir = std::env::temp_dir().join(format!("x_std_clean_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // 测试文件：`std.testing` 只能在测试文件里用。
        let file = dir.join("all_test.x");
        let uses: String = super::SOURCES.iter().map(|(n, _)| format!("use std.{n}\n")).collect();
        std::fs::write(&file, uses).unwrap();
        let report = crate::check_paths(&[file.to_str().unwrap()]).unwrap();
        let in_std: Vec<String> = report.diags.iter().filter(|d| d.file.starts_with("std/")).map(|d| format!("{}: {:?}", d.file, d.diag)).collect();
        assert!(in_std.is_empty(), "标准库有诊断：{in_std:#?}");
        // 用户文件只有"引入了却没有用到"。
        assert!(report.diags.iter().all(|d| d.diag.code == "X0162"), "{:#?}", report.diags.iter().map(|d| &d.diag).collect::<Vec<_>>());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
