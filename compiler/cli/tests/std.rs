//! 标准库里用 X 写的部分，用 X 写的测试来测：`x test compiler/cli/tests/std`。

use std::path::Path;
use std::process::Command;

#[test]
fn standard_library_tests_pass() {
    passes("tests/std");
}

/// 补全计划的验收程序，做好一个加一个。
#[test]
fn example_programs_pass() {
    passes("../../examples/pick");
}

fn passes(dir: &str) {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join(dir);
    let o = Command::new(env!("CARGO_BIN_EXE_x")).arg("test").arg(dir).output().expect("能运行 x");
    assert!(o.status.success(), "{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
}
