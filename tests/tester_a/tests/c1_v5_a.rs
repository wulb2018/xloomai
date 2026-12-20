//! C1 A7–A10 ABI v5 联调测试：原生函数与签名校验、v4/v5 共存、Relight/MemCanvas 端到端草稿提交、PerfTuner 膜与跨 Pending trial。
#![cfg(all(target_os = "windows", target_arch = "x86_64", target_env = "msvc"))]

use std::fs;
use std::path::PathBuf;
use std::time::Duration;
use x_runtime::{Access, Event, Field, Plan, Runtime, State};

fn workspace_root() -> PathBuf {
    let mut dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    dir.pop(); // tests
    dir.pop(); // workspace root
    dir
}

fn temp_dir(name: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("x_tester_a_c1v5_{}_{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).expect("create temp dir");
    p
}

fn logs_of(rt: &Runtime) -> Vec<String> {
    rt.events()
        .into_iter()
        .filter_map(|e| match e {
            Event::Log { msg, .. } => Some(msg),
            _ => None,
        })
        .collect()
}

// --- C1 A7: 原生函数（trim/upper/lower/fmt_f64）与未知/错签名拒绝链接 ---

#[test]
fn c1_a7_native_funcs_and_unknown_or_bad_sig_rejected() {
    let dir = temp_dir("a7_native");

    // 1. 调用 native.str_trim / str_upper / str_lower / fmt_f64
    let ok_xir = r#"xir 0.1
unit "m.Nat"

data @m.raw = "  \u{3000}abC  "

extern func @native.str_trim(ptr, ptr, i64) -> (ptr, i64)
extern func @native.str_upper(ptr, ptr, i64) -> (ptr, i64)
extern func @native.str_lower(ptr, ptr, i64) -> (ptr, i64)
extern func @native.fmt_f64(ptr, f64) -> (ptr, i64)

strand "m.Nat" @1 {
    state size 0 align 1
    weave @m.Nat.w frame 4 align 4
}

func @m.Nat.w(ptr) -> (i32) step {
b0(v0: ptr):
    v1 = host.owner_call
    v2 = data @m.raw
    v3 = iconst.i64 10
    v4, v5 = call @native.str_trim(v1, v2, v3)
    v6, v7 = call @native.str_upper(v1, v4, v5)
    host.log v6, v7
    v8, v9 = call @native.str_lower(v1, v6, v7)
    host.log v8, v9
    v10 = fconst.f64 1.5
    v11, v12 = call @native.fmt_f64(v1, v10)
    host.log v11, v12
    v13 = iconst.i32 0
    return v13
}
"#;
    let unit = x_codegen::read_unit(ok_xir).unwrap();
    let xs = dir.join("nat.xs");
    x_codegen::build(&unit, &xs).unwrap();
    let rt = Runtime::new().unwrap();
    let id = rt.weave(&xs).unwrap();
    assert_eq!(rt.state(id), Some(State::Active));
    assert_eq!(logs_of(&rt), vec!["ABC", "abc", "1.5"]);
    rt.unweave_all();
    assert_eq!(rt.live_region_bytes(), 0);

    // 2. 未知原生函数拒绝链接
    let unknown_xir = r#"xir 0.1
unit "m.Unk"
extern func @native.no_such_fn() -> ()
strand "m.Unk" @1 {
    state size 0 align 1
    weave @m.Unk.w frame 4 align 4
}
func @m.Unk.w(ptr) -> (i32) step {
b0(v0: ptr):
    call @native.no_such_fn()
    v1 = iconst.i32 0
    return v1
}
"#;
    let u_unk = x_codegen::read_unit(unknown_xir).unwrap();
    assert!(
        x_codegen::build(&u_unk, &dir.join("unk.xs")).is_err(),
        "未知原生函数应拒绝链接"
    );

    // 3. 已知原生函数错误签名拒绝链接
    let bad_sig_xir = r#"xir 0.1
unit "m.BadSig"
extern func @native.fmt_f64(i64) -> (i64)
strand "m.BadSig" @1 {
    state size 0 align 1
    weave @m.BadSig.w frame 4 align 4
}
func @m.BadSig.w(ptr) -> (i32) step {
b0(v0: ptr):
    v1 = iconst.i64 1
    v2 = call @native.fmt_f64(v1)
    v3 = iconst.i32 0
    return v3
}
"#;
    let u_bad = x_codegen::read_unit(bad_sig_xir).unwrap();
    assert!(
        x_codegen::build(&u_bad, &dir.join("badsig.xs")).is_err(),
        "原生函数签名不符应拒绝链接"
    );

    let _ = fs::remove_dir_all(&dir);
}

// --- C1 A8: v4 与 v5 在同一宿主独立织入 ---

#[test]
fn c1_a8_v4_and_v5_coexist_in_same_host() {
    let dir = temp_dir("a8_v4_v5");
    let v4_src = r#"xir 0.1
unit "m.V4Strand"
data @m.s = "FROM_V4"
strand "m.V4Strand" @1 {
    state size 0 align 1
    weave @m.V4Strand.w frame 4 align 4
}
func @m.V4Strand.w(ptr) -> (i32) step {
b0(v0: ptr):
    v1 = data @m.s
    v2 = iconst.i64 7
    host.log v1, v2
    v3 = iconst.i32 0
    return v3
}
"#;
    let v5_src = r#"xir 0.1
unit "m.V5Strand"
data @m.s = "FROM_V5"
strand "m.V5Strand" @2 {
    state size 8 align 8
    weave @m.V5Strand.w frame 4 align 4
}
func @m.V5Strand.w(ptr) -> (i32) step {
b0(v0: ptr):
    v1 = data @m.s
    v2 = iconst.i64 7
    host.log v1, v2
    v3 = iconst.i32 0
    return v3
}
"#;
    let xs_v4 = dir.join("v4.xs");
    let xs_v5 = dir.join("v5.xs");
    x_codegen::build_v4(&x_codegen::read_unit(v4_src).unwrap(), &xs_v4).unwrap();
    x_codegen::build(&x_codegen::read_unit(v5_src).unwrap(), &xs_v5).unwrap();

    let rt = Runtime::new().unwrap();
    let id4 = rt.weave(&xs_v4).unwrap();
    let id5 = rt.weave(&xs_v5).unwrap();
    assert_eq!(rt.state(id4), Some(State::Active));
    assert_eq!(rt.state(id5), Some(State::Active));
    let logs = logs_of(&rt);
    assert!(logs.contains(&"FROM_V4".to_string()) && logs.contains(&"FROM_V5".to_string()));
    rt.unweave_all();
    assert_eq!(rt.live_region_bytes(), 0);
    let _ = fs::remove_dir_all(&dir);
}

// --- C1 A9: owner_new/alloc/free/owner_free 回收 + Relight 与 MemCanvas 端到端草稿提交 ---

#[test]
fn c1_a9_owner_lifecycle_and_relight_memcanvas_end_to_end() {
    let dir = temp_dir("a9_relight");

    // 1. owner_new / alloc / free / owner_free，整体拆出后 live_region_bytes 归零
    let owner_xir = r#"xir 0.1
unit "m.Own"
strand "m.Own" @1 {
    state size 0 align 1
    weave @m.Own.w frame 4 align 4
}
func @m.Own.w(ptr) -> (i32) step {
b0(v0: ptr):
    v1 = host.owner_new
    v2 = iconst.i64 64
    v3 = iconst.i64 8
    v4 = host.alloc v1, v2, v3
    host.free v1, v4
    v5 = iconst.i64 0
    v6 = host.alloc v1, v5, v3
    host.owner_free v1
    v7 = iconst.i32 0
    return v7
}
"#;
    let own_xs = dir.join("own.xs");
    x_codegen::build(&x_codegen::read_unit(owner_xir).unwrap(), &own_xs).unwrap();
    {
        let rt = Runtime::new().unwrap();
        let id = rt.weave(&own_xs).unwrap();
        assert_eq!(rt.state(id), Some(State::Active));
        rt.unweave_all();
        assert_eq!(rt.live_region_bytes(), 0);
    }

    // 2. M3 降级 + C1 编译：acme_canvas.MemCanvas + photo_tools.relight.Relight 正常织入与草稿提交
    let root = workspace_root();
    let canvas_pkg = root.join("spec").join("examples").join("acme_canvas");
    let photo_pkg = root.join("spec").join("examples").join("photo_tools");

    let mut xs_files = Vec::new();
    for pkg in [&canvas_pkg, &photo_pkg] {
        let prog = x_sema::load_program(&[pkg.to_str().unwrap()]).unwrap();
        assert!(prog.report.diags.is_empty(), "{:?}", prog.report.diags);
        let lowered = x_lower::lower(&prog);
        assert!(lowered.diags.is_empty(), "{:?}", lowered.diags);
        assert!(lowered.invalid.is_empty(), "{:?}", lowered.invalid);
        for u in &lowered.units {
            if u.strand.is_some() {
                let out_xs = dir.join(format!("{}.xs", u.name));
                x_codegen::build(u, &out_xs).unwrap();
                xs_files.push((u.name.clone(), out_xs));
            }
        }
    }

    let mem_canvas = xs_files
        .iter()
        .find(|(n, _)| n == "acme_canvas.MemCanvas")
        .map(|(_, p)| p.clone())
        .expect("应生成 acme_canvas.MemCanvas.xs");
    let relight = xs_files
        .iter()
        .find(|(n, _)| n == "photo_tools.relight.Relight")
        .map(|(_, p)| p.clone())
        .expect("应生成 photo_tools.relight.Relight.xs");

    let rt = Runtime::new().unwrap();
    let c_id = rt.weave(&mem_canvas).unwrap();
    let r_id = rt.weave(&relight).unwrap();
    assert_eq!(rt.state(c_id), Some(State::Active));
    assert_eq!(rt.state(r_id), Some(State::Active));

    let info = rt.image_info(r_id).expect("Relight 应有 v5 元数据");
    assert!(
        info.tools.contains_key("brighten"),
        "Relight 应声明 brighten 工具: {:?}",
        info.tools
    );
    let draft = unsafe { rt.invoke_tool_v5(r_id, "brighten", vec![16], 16) }
        .expect("brighten 草稿应成功");
    assert_eq!(draft.bytes().len(), 16);
    rt.apply_v5(draft).expect("Relight 正常提交应成功");

    rt.unweave_all();
    assert_eq!(rt.live_region_bytes(), 0);
    let _ = fs::remove_dir_all(&dir);
}

// --- C1 A10: PerfTuner 膜绑定与跨 Pending 的 trial 保留/撤销 ---

#[test]
fn c1_a10_perftuner_membrane_plan_and_trial_across_pending() {
    let dir = temp_dir("a10_perftuner");
    let src = workspace_root().join("spec").join("examples").join("perf_tuner.x");
    let prog = x_sema::load_program(&[src.to_str().unwrap()]).unwrap();
    assert!(prog.report.diags.is_empty(), "{:?}", prog.report.diags);
    let lowered = x_lower::lower(&prog);
    assert!(lowered.diags.is_empty(), "{:?}", lowered.diags);
    assert!(lowered.invalid.is_empty(), "{:?}", lowered.invalid);

    let unit = lowered
        .units
        .iter()
        .find(|u| u.strand.is_some())
        .expect("应生成 PerfTuner 线单元");
    let xs = dir.join("perf_tuner.xs");
    x_codegen::build(unit, &xs).unwrap();

    // 0. 缺少膜字段绑定应报错
    {
        let rt = Runtime::new().unwrap();
        let fps = Field::new("engine.fps", Access::Exclusive, 72.0f32.to_le_bytes().to_vec());
        let bad_plan = Plan::default().write(fps);
        assert!(rt.weave_with(&xs, &bad_plan).is_err(), "缺少膜字段绑定应拒绝织入");
    }

    // 1. 帧率 72.0 >= 60.0 -> 首个 trial 通过并保留 lod_bias 直到拆出
    {
        let fps = Field::new("engine.fps", Access::Exclusive, 72.0f32.to_le_bytes().to_vec());
        let mode = Field::new("engine.mode", Access::Exclusive, vec![0u8]);
        let bias = Field::new("engine.lod_bias", Access::Exclusive, 0.0f32.to_le_bytes().to_vec());
        let vol = Field::new("engine.volume", Access::Layered, 1.0f32.to_le_bytes().to_vec());
        let plan = Plan::default()
            .write(fps.clone())
            .write(mode.clone())
            .write(bias.clone())
            .write(vol.clone());

        let rt = Runtime::new().unwrap();
        let id = rt.weave_with(&xs, &plan).unwrap();
        assert!(rt.run_until(Duration::from_secs(3), |r| {
            r.state(id) == Some(State::Active)
        }));
        assert_eq!(mode.read(), vec![1u8], "mode 应写入 1");
        let cur_bias = f32::from_le_bytes(bias.read().try_into().unwrap());
        assert!(cur_bias > 0.0, "帧率达标时应保留 lod_bias，实际: {cur_bias}");

        rt.unweave_all();
        assert_eq!(mode.read(), vec![0u8], "拆出后 mode 应恢复为 0");
        assert_eq!(
            f32::from_le_bytes(bias.read().try_into().unwrap()),
            0.0,
            "拆出后 lod_bias 应恢复为 0.0"
        );
    }

    // 2. 帧率 30.0 < 60.0 -> 每个 trial 都回滚 lod_bias，但 mode 保留到拆出
    {
        let fps = Field::new("engine.fps", Access::Exclusive, 30.0f32.to_le_bytes().to_vec());
        let mode = Field::new("engine.mode", Access::Exclusive, vec![0u8]);
        let bias = Field::new("engine.lod_bias", Access::Exclusive, 0.0f32.to_le_bytes().to_vec());
        let vol = Field::new("engine.volume", Access::Layered, 1.0f32.to_le_bytes().to_vec());
        let plan = Plan::default()
            .write(fps.clone())
            .write(mode.clone())
            .write(bias.clone())
            .write(vol.clone());

        let rt = Runtime::new().unwrap();
        let id = rt.weave_with(&xs, &plan).unwrap();
        assert!(rt.run_until(Duration::from_secs(3), |r| {
            r.state(id) == Some(State::Active)
        }));
        assert_eq!(mode.read(), vec![1u8]);
        assert_eq!(
            f32::from_le_bytes(bias.read().try_into().unwrap()),
            0.0,
            "帧率不足时所有 trial 均应撤销，lod_bias 恢复为 0.0"
        );

        rt.unweave_all();
        assert_eq!(mode.read(), vec![0u8]);
    }

    let _ = fs::remove_dir_all(&dir);
}
