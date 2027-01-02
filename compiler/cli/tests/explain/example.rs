use std::{fs, path::Path};

pub fn example(dir: &Path, code: &str, body: &str, wrong: bool) {
    assert!(!body.trim().is_empty(), "{code}");
    fs::create_dir_all(dir).unwrap();
    let mut file = dir.join("demo.x");
    let mut src = String::new();
    for line in body.lines() {
        if let Some(name) = line.strip_prefix("// file: ") {
            assert!(Path::new(name).components().all(|c| matches!(c, std::path::Component::Normal(_))));
            if !src.is_empty() {
                fs::write(&file, &src).unwrap();
                src.clear();
            }
            file = dir.join(name);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
        } else {
            src.push_str(line);
            src.push('\n');
        }
    }
    fs::write(file, src).unwrap();
    // 只选主包。把依赖的目录也作为根包检查会改变网络权限的含义。
    let main = dir.join("main.x");
    let input = if main.exists() { main.as_path() } else { dir };
    let report = x_sema::check_paths(&[input.to_str().unwrap()]).unwrap();
    assert!(report.io_errors.is_empty() && report.files > 0, "{code} {:?}", report.io_errors);
    let got: Vec<_> = report.diags.iter().map(|d| d.diag.code).collect();
    assert_eq!(!got.is_empty(), wrong, "{code}: {got:?}\n{body}");
    assert!(got.iter().all(|c| *c == code), "{code}: {got:?}\n{body}");
}
