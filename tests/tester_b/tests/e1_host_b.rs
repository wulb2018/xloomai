//! E1 宿主 B1–B5：从 counting.x 构建镜像，再用 xhost 织入、调用、换线和拆出。
#![cfg(target_arch = "x86_64")]

mod common;

use common::e1::*;
use std::path::PathBuf;

fn build_counting() -> PathBuf {
    let dir = workdir("host");
    let src = repo().join("runtime/host/demo/counting.x");
    let out = x(&[
        "build",
        src.to_str().unwrap(),
        "--out",
        dir.to_str().unwrap(),
    ]);
    assert_eq!(code(&out), 0, "{}", both(&out));
    dir
}

fn img(dir: &PathBuf, name: &str) -> String {
    dir.join(name).to_string_lossy().into_owned()
}

fn removed_unmap_ok(text: &str) {
    for line in text.lines() {
        if line.starts_with("Removed ") {
            assert!(
                line.contains("unmapped: Some(true)"),
                "最终 Removed 应确认解除映射：{line}"
            );
        }
    }
}

#[test]
fn e1_host_b1_build_activate_order_and_missing_provider() {
    let dir = build_counting();
    for name in [
        "counting.Counter.xs",
        "counting.DoubleCounter.xs",
        "counting.Bumper.xs",
    ] {
        assert!(dir.join(name).is_file(), "缺少 {name}");
    }

    let bumper = img(&dir, "counting.Bumper.xs");
    let counter = img(&dir, "counting.Counter.xs");
    let a = xhost(&[&bumper, &counter, "--call", "2.get"]);
    assert_eq!(code(&a), 0, "{}", both(&a));
    assert!(stdout(&a).contains("2.get = 1000"), "{}", stdout(&a));

    let b = xhost(&[&counter, &bumper, "--call", "1.get", "--call", "2.bump=7"]);
    assert_eq!(code(&b), 0, "{}", both(&b));
    assert!(stdout(&b).contains("1.get = 1000"), "{}", stdout(&b));
    assert!(stdout(&b).contains("2.bump = 1007"), "{}", stdout(&b));

    let missing = xhost(&[&bumper]);
    assert_eq!(code(&missing), 1, "{}", both(&missing));
    let text = both(&missing);
    assert!(text.contains("waits for dependency"), "{text}");
    assert!(stdout(&missing).contains("Removed"), "{}", stdout(&missing));
    removed_unmap_ok(&stdout(&missing));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn e1_host_b2_tools_seed_bump_and_unweave_consumer() {
    let dir = build_counting();
    let bumper = img(&dir, "counting.Bumper.xs");
    let counter = img(&dir, "counting.Counter.xs");
    let out = xhost(&[
        &bumper,
        &counter,
        "--tools",
        "--call",
        "2.get",
        "--call",
        "1.bump=7",
        "--remove",
        "1",
        "--call",
        "2.get",
    ]);
    assert_eq!(code(&out), 0, "{}", both(&out));
    let text = stdout(&out);
    assert!(text.contains("1.bump(by: I64) -> I64"), "{text}");
    assert!(text.contains("2.get() -> I64"), "{text}");
    assert!(text.contains("2.get = 1000"), "{text}");
    assert!(text.contains("1.bump = 1007"), "{text}");
    assert!(text.contains("2.get = 7"), "{text}");

    let zeros = xhost(&[
        &bumper,
        &counter,
        "--call",
        "1.bump=7",
        "--call",
        "1.bump=0",
        "--call",
        "1.bump=-3",
        "--remove",
        "1",
        "--call",
        "2.get",
    ]);
    assert_eq!(code(&zeros), 0, "{}", both(&zeros));
    let z = stdout(&zeros);
    let bumps: Vec<&str> = z.lines().filter(|l| l.starts_with("1.bump = ")).collect();
    assert_eq!(bumps, ["1.bump = 1007", "1.bump = 1007", "1.bump = 1004"], "{z}");
    assert!(z.contains("2.get = 4"), "{z}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn e1_host_b3_replace_keeps_slot_and_reseeds() {
    let dir = build_counting();
    let bumper = img(&dir, "counting.Bumper.xs");
    let counter = img(&dir, "counting.Counter.xs");
    let double = img(&dir, "counting.DoubleCounter.xs");
    let out = xhost(&[
        &bumper,
        &counter,
        "--replace",
        "2",
        &double,
        "--call",
        "2.get",
        "--call",
        "1.bump=3",
        "--remove",
        "1",
        "--call",
        "2.get",
    ]);
    assert_eq!(code(&out), 0, "{}", both(&out));
    let text = stdout(&out);
    assert!(text.contains("Committed"), "{text}");
    assert!(text.contains("2.get = 2000"), "{text}");
    assert!(text.contains("1.bump = 2006"), "{text}");
    assert!(text.contains("2.get = 6"), "{text}");
    for line in text.lines() {
        if line.starts_with("Removed ") {
            assert!(
                line.contains("unmapped: Some(true)"),
                "换线后的 Removed 应确认解除映射：{line}"
            );
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn e1_host_b4_usage_and_runtime_errors() {
    let dir = build_counting();
    let bumper = img(&dir, "counting.Bumper.xs");
    let counter = img(&dir, "counting.Counter.xs");

    let bad_index = xhost(&[&counter, "--call", "9.get"]);
    assert_eq!(code(&bad_index), 2, "{}", both(&bad_index));

    let missing_arg = xhost(&[&counter, "--call"]);
    assert_eq!(code(&missing_arg), 2, "{}", both(&missing_arg));

    let overflow = xhost(&[&counter, "--call", "1.get=999999999999999999999"]);
    assert_eq!(code(&overflow), 2, "{}", both(&overflow));

    let removed = xhost(&[&counter, "--remove", "1", "--call", "1.get"]);
    assert_eq!(code(&removed), 2, "{}", both(&removed));

    let no_tool = xhost(&[&counter, "--call", "1.missing"]);
    assert_eq!(code(&no_tool), 1, "{}", both(&no_tool));
    assert!(stdout(&no_tool).contains("Removed"), "{}", stdout(&no_tool));

    let bad_sig = xhost(&[&counter, "--call", "1.get=1"]);
    assert_eq!(code(&bad_sig), 1, "{}", both(&bad_sig));
    assert!(stdout(&bad_sig).contains("Removed"), "{}", stdout(&bad_sig));

    let damaged = dir.join("damaged.xs");
    std::fs::write(&damaged, b"not-an-image").unwrap();
    let bad_replace = xhost(&[&counter, "--replace", "1", damaged.to_str().unwrap()]);
    assert_eq!(code(&bad_replace), 1, "{}", both(&bad_replace));
    assert!(
        stdout(&bad_replace).contains("Removed") || both(&bad_replace).contains("xhost"),
        "{}",
        both(&bad_replace)
    );
    let _ = std::fs::remove_dir_all(&dir);
    let _ = bumper;
}

#[test]
fn e1_host_b5_unweave_order_unmap_wait_and_legacy_list() {
    let dir = build_counting();
    let bumper = img(&dir, "counting.Bumper.xs");
    let counter = img(&dir, "counting.Counter.xs");
    let out = xhost(&[&bumper, &counter, "--call", "1.bump=1"]);
    assert_eq!(code(&out), 0, "{}", both(&out));
    let text = stdout(&out);
    let bumper_off = text
        .find("Deactivated { id: 1, name: \"counting.Bumper\"")
        .expect(&text);
    let counter_off = text
        .find("Deactivated { id: 2, name: \"counting.Counter\"")
        .expect(&text);
    assert!(bumper_off < counter_off, "消费方应先撤销：{text}");
    removed_unmap_ok(&text);

    let listed = xhost(&[&counter]);
    assert_eq!(code(&listed), 0, "{}", both(&listed));
    assert!(
        stdout(&listed).contains("counting.Counter"),
        "{}",
        stdout(&listed)
    );

    let waited = xhost(&["--wait-ms", "1", &bumper]);
    assert_eq!(code(&waited), 1, "{}", both(&waited));
    let wait_text = both(&waited);
    assert!(
        wait_text.contains("still waits") || wait_text.contains("not active yet"),
        "{wait_text}"
    );

    let pack = workdir("wait-pack");
    write(&pack.join("x.pack"), "pack waitpack @1.0.0\n");
    write(
        &pack.join("view.x"),
        "/// 画面。\ninterface View @1 {\n    /// 读。\n    fn read() -> I64\n}\n\n/// 画面。\nstrand Screen @1 {\n    /// 画面服务。\n    give screen: View@1\n\n    weave {\n        provide screen = self\n    }\n\n    fn read() -> I64 {\n        return 1\n    }\n}\n",
    );
    write(
        &pack.join("waiter.x"),
        "/// 等待画面。\nstrand Waiter @1 {\n    need screen: View@1 optional\n\n    weave {\n        during screen {\n            wait 200ms\n            const n = screen.read()\n            log(\"\\{n}\")\n        }\n    }\n\n    /// 固定返回 42。\n    tool ping() -> I64 {\n        return 42\n    }\n}\n",
    );
    let built = pack.join("out");
    std::fs::create_dir_all(&built).unwrap();
    let built_out = x(&[
        "build",
        pack.to_str().unwrap(),
        "--out",
        built.to_str().unwrap(),
    ]);
    assert_eq!(code(&built_out), 0, "{}", both(&built_out));
    let waiter = built.join("waitpack.Waiter.xs");
    let view = built.join("waitpack.Screen.xs");
    assert!(waiter.is_file(), "缺少 {}", waiter.display());
    assert!(view.is_file(), "缺少 {}", view.display());
    let hang = xhost(&[
        "--wait-ms",
        "20",
        waiter.to_str().unwrap(),
        view.to_str().unwrap(),
        "--call",
        "1.ping",
    ]);
    assert_eq!(
        code(&hang),
        1,
        "during 等待 200ms 时，20ms 预算应超时退出：{}",
        both(&hang)
    );
    let hang_text = both(&hang);
    assert!(
        hang_text.contains("timed out") || hang_text.contains("still waits"),
        "{hang_text}"
    );
    assert!(stdout(&hang).contains("Removed"), "{}", stdout(&hang));

    let ready = xhost(&[
        "--wait-ms",
        "500",
        waiter.to_str().unwrap(),
        view.to_str().unwrap(),
        "--call",
        "1.ping",
    ]);
    assert_eq!(code(&ready), 0, "{}", both(&ready));
    assert!(stdout(&ready).contains("1.ping = 42"), "{}", stdout(&ready));

    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&pack);
}
