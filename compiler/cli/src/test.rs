//! `x test`：单元测试（spec/testing.md 第 6 节）。
//!
//! 现在做到：检查、按 `-k` 选出测试、工具说明的快照（6.1）、人看的输出和 `--json`。
//! 运行测试要等测试单元（spec/xir.md 第 14 节）评审定稿、测试宿主 `xtest`（需求单 022）做好，
//! 在那之前每个测试都报"跳过"。

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use crate::display;

const USAGE: &str = "用法：x test [路径...] [-k 文字] [--json] [--update] [--timeout 秒]";

/// 还不能运行时的说明。
const NOT_YET: &str = "测试单元还没实现（spec/xir.md 第 14 节待评审，需求单 022）";

struct Opts {
    paths: Vec<String>,
    filter: Option<String>,
    json: bool,
    update: bool,
}

fn parse(args: &[String]) -> Option<Opts> {
    let mut o = Opts { paths: Vec::new(), filter: None, json: false, update: false };
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "-k" => o.filter = Some(it.next()?.clone()),
            "--json" => o.json = true,
            "--update" => o.update = true,
            // 真实时间的上限：运行测试时由 `x test` 结束子进程（testing.md 第 6 节）。
            "--timeout" => {
                it.next()?.parse::<u64>().ok().filter(|&s| s > 0)?;
            }
            s if s.starts_with('-') => return None,
            s => o.paths.push(s.to_string()),
        }
    }
    if o.paths.is_empty() {
        o.paths.push(".".into());
    }
    Some(o)
}

/// 给的是文件时，测试它所在的模块：换成它的目录（testing.md 第 6 节）。
fn module_dirs(paths: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for p in paths {
        let path = Path::new(p);
        let dir = if path.is_file() {
            path.parent().filter(|d| !d.as_os_str().is_empty()).map(|d| d.to_string_lossy().into_owned()).unwrap_or_else(|| ".".into())
        } else {
            p.clone()
        };
        if !out.contains(&dir) {
            out.push(dir);
        }
    }
    out
}

pub fn run(args: &[String]) -> ExitCode {
    let Some(o) = parse(args) else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    let dirs = module_dirs(&o.paths);
    let refs: Vec<&str> = dirs.iter().map(|s| s.as_str()).collect();
    let p = match x_sema::load_program(&refs) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    };
    let mut errors = p.report.io_errors.len();
    for e in &p.report.io_errors {
        eprintln!("{e}");
    }
    for fd in &p.report.diags {
        errors += usize::from(!fd.diag.is_warning());
        eprintln!("{}", fd.diag.render(&fd.file));
    }
    if errors > 0 {
        eprintln!("检查发现 {errors} 个错误，没有运行测试");
        return ExitCode::from(2);
    }

    // 工具说明的快照（6.1）。
    let mut snap_diff = 0;
    for st in x_lower::tools::describe(&p).iter().filter(|s| s.tools > 0) {
        let dir = st.path.parent().unwrap_or(Path::new(".")).join("_snapshots");
        let file = dir.join(format!("{}.tools.json", st.name));
        let now = format!("{}\n", st.json);
        if o.update {
            let wrote = std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(&file, &now));
            if let Err(e) = wrote {
                eprintln!("{}: 无法写入：{e}", display(&rel(&file)));
                return ExitCode::from(2);
            }
            if !o.json {
                println!("写入 {}", display(&rel(&file)));
            }
            continue;
        }
        let Ok(old) = std::fs::read_to_string(&file) else { continue };
        let old = old.replace("\r\n", "\n");
        if old.trim_end() == now.trim_end() {
            continue;
        }
        snap_diff += 1;
        let lines = diff(&old, &now);
        if o.json {
            let ls: Vec<String> = lines.iter().map(|l| esc(l)).collect();
            println!("{{\"snapshot\": {}, \"status\": \"differ\", \"diff\": [{}]}}", esc(&display(&rel(&file))), ls.join(", "));
        } else {
            println!("SNAP {} 和现在的工具说明不同", display(&rel(&file)));
            for l in &lines {
                println!("  {l}");
            }
            println!("  接受新的说明：x test --update");
        }
    }

    // 测试。
    let mut total = 0;
    for &f in &p.selected {
        let file = &p.world.files[f];
        if !file.test {
            continue;
        }
        let Some(ast) = &file.ast else { continue };
        for item in &ast.items {
            let x_syntax::ast::ItemKind::Test(t) = &item.kind else { continue };
            if o.filter.as_ref().is_some_and(|k| !t.desc.contains(k.as_str())) {
                continue;
            }
            total += 1;
            let path = display(&rel(&file.path));
            if o.json {
                println!(
                    "{{\"test\": {}, \"file\": {}, \"line\": {}, \"status\": \"skip\", \"message\": {}}}",
                    esc(&t.desc),
                    esc(&path),
                    item.pos.line,
                    esc(NOT_YET)
                );
            } else {
                println!("SKIP {path}:{} {}", item.pos.line, t.desc);
            }
        }
    }
    if o.json {
        println!("{{\"summary\": {{\"total\": {total}, \"pass\": 0, \"fail\": 0, \"skip\": {total}, \"snapshots\": {snap_diff}}}}}");
    } else {
        let snaps = if snap_diff > 0 { format!("；快照不同 {snap_diff}") } else { String::new() };
        println!("共 {total} 个测试：通过 0，失败 0，跳过 {total}{snaps}");
        if total > 0 {
            println!("（{NOT_YET}）");
        }
    }
    if snap_diff > 0 {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}

/// 相对当前目录的路径，用于显示和重跑的命令。
fn rel(p: &Path) -> PathBuf {
    std::env::current_dir().ok().and_then(|cwd| p.strip_prefix(&cwd).ok().map(Path::to_path_buf)).unwrap_or_else(|| p.to_path_buf())
}

/// 按行比较，只列出不同的行：`- 旧`、`+ 新`（最长公共子序列）。
fn diff(old: &str, new: &str) -> Vec<String> {
    let a: Vec<&str> = old.lines().collect();
    let b: Vec<&str> = new.lines().collect();
    let (n, m) = (a.len(), b.len());
    let mut lcs = vec![vec![0u32; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            lcs[i][j] = if a[i] == b[j] { lcs[i + 1][j + 1] + 1 } else { lcs[i + 1][j].max(lcs[i][j + 1]) };
        }
    }
    let (mut i, mut j) = (0, 0);
    let mut out = Vec::new();
    while i < n || j < m {
        if i < n && j < m && a[i] == b[j] {
            i += 1;
            j += 1;
        } else if i < n && (j == m || lcs[i + 1][j] >= lcs[i][j + 1]) {
            out.push(format!("- {}", a[i].trim()));
            i += 1;
        } else {
            out.push(format!("+ {}", b[j].trim()));
            j += 1;
        }
    }
    out
}

/// JSON 字符串。
fn esc(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diff_lists_changed_lines() {
        let d = diff("a\nb\nc\n", "a\nB\nc\nd\n");
        assert_eq!(d, vec!["- b", "+ B", "+ d"]);
    }

    #[test]
    fn esc_quotes_and_controls() {
        assert_eq!(esc("a\"b\\c\n"), "\"a\\\"b\\\\c\\n\"");
    }
}
