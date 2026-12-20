//! C1 A1–A6 代码生成测试：入口诊断、整数与指针、浮点与转换、SSA 与控制流、调用与内存、规范示例 COFF 与 v5 镜像。
#![cfg(all(target_os = "windows", target_arch = "x86_64", target_env = "msvc"))]

use std::fs;
use std::path::PathBuf;
use x_runtime::{Event, Runtime, State};

fn workspace_root() -> PathBuf {
    let mut dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    dir.pop(); // tests
    dir.pop(); // workspace root
    dir
}

fn temp_dir(name: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("x_tester_a_c1_{}_{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).expect("create temp dir");
    p
}

fn build_and_run_v5(tag: &str, xir: &str) -> (Runtime, u64, PathBuf) {
    let dir = temp_dir(tag);
    let xs = dir.join(format!("{tag}.xs"));
    let unit = x_codegen::read_unit(xir).unwrap_or_else(|e| panic!("read_unit 失败:\n{e}"));
    x_codegen::build(&unit, &xs).unwrap_or_else(|e| panic!("build 失败:\n{e}"));
    let rt = Runtime::new().unwrap();
    let id = rt.weave(&xs).unwrap_or_else(|e| panic!("weave 失败: {e}"));
    (rt, id, dir)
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

fn faults_of(rt: &Runtime) -> Vec<String> {
    rt.events()
        .into_iter()
        .filter_map(|e| match e {
            Event::Fault { detail, .. } => Some(detail),
            _ => None,
        })
        .collect()
}

// --- C1 A1: 入口和诊断、直接传 Unit 校验、库单元只出 COFF ---

#[test]
fn c1_a1_entry_diagnostics_direct_unit_verify_and_library_unit() {
    // 1. 文本输入保留 XIR 错误码和行列号
    let err = x_codegen::read_unit("xir 0.2\nunit \"m.S\"\n").unwrap_err();
    let msg = err.to_string();
    assert!(msg.contains("X1013") && msg.contains("1:"), "应保留错误码和行号: {msg}");

    // 2. 直接传入非法 Unit 也必须执行校验
    let (mut bad_unit, _) = x_xir::check("xir 0.1\nunit \"m.S\" library\n");
    bad_unit.funcs.push(x_xir::Func {
        name: "m.bad".into(),
        params: vec![x_xir::MType::I32],
        rets: vec![x_xir::MType::I32],
        kind: x_xir::FuncKind::Local,
        blocks: vec![], // 空块函数 -> X1007
        pos: x_xir::Pos { line: 1, col: 1 },
    });
    let obj_err = x_codegen::object(&bad_unit).unwrap_err().to_string();
    assert!(obj_err.contains("X1007"), "直接传入非法 Unit 应报 X1007: {obj_err}");

    // 3. 合法库单元可以生成 AMD64 COFF，但不能链接为 .xs
    let lib_src = r#"xir 0.1
unit "m.lib" library

func @m.lib.add(i64, i64) -> (i64) {
b0(v0: i64, v1: i64):
    v2 = iadd v0, v1
    return v2
}
"#;
    let lib_unit = x_codegen::read_unit(lib_src).unwrap();
    let obj = x_codegen::object(&lib_unit).unwrap();
    assert!(obj.len() > 20 && obj[0] == 0x64 && obj[1] == 0x86, "应生成 AMD64 COFF (0x8664)");

    let dir = temp_dir("a1_lib");
    let xs = dir.join("lib.xs");
    let link_err = x_codegen::build(&lib_unit, &xs).unwrap_err().to_string();
    assert!(
        link_err.contains("库单元") || link_err.contains(".obj"),
        "库单元不能生成线镜像: {link_err}"
    );
    let _ = fs::remove_dir_all(&dir);
}

// --- C1 A2: 整数与指针、除零与溢出断线区分 ---

#[test]
fn c1_a2_integers_pointers_and_distinct_divzero_vs_overflow_faults() {
    // 1. 正常运算：各位宽、移位、无符号与有符号比较、指针差
    let ok_xir = r#"xir 0.1
unit "m.IntOk"

data @m.ok = "INT_OK"
data @m.bad = "INT_BAD"

strand "m.IntOk" @1 {
    state size 0 align 1
    weave @m.IntOk.w frame 4 align 4
}

func @m.IntOk.w(ptr) -> (i32) step {
b0(v0: ptr):
    v1 = iconst.i8 -1
    v2 = iconst.i8 1
    v3 = icmp.slt v1, v2
    v4 = icmp.ugt v1, v2
    v5 = band v3, v4
    v6 = iconst.i64 100
    v7 = iconst.i64 23
    v8 = iadd.s v6, v7
    v9 = isub.s v8, v7
    v10 = imul.s v9, v7
    v11 = sdiv v10, v7
    v12 = icmp.eq v11, v6
    v13 = band v5, v12
    v14 = slot 16, 8
    v15 = iconst.i64 8
    v16 = padd v14, v15
    v17 = pdiff v16, v14
    v18 = icmp.eq v17, v15
    v19 = band v13, v18
    brif v19, ok, bad
ok:
    v20 = data @m.ok
    v21 = iconst.i64 6
    host.log v20, v21
    v22 = iconst.i32 0
    return v22
bad:
    v23 = data @m.bad
    v24 = iconst.i64 7
    fail v23, v24
}
"#;
    let (rt, id, dir) = build_and_run_v5("a2_int_ok", ok_xir);
    assert_eq!(rt.state(id), Some(State::Active));
    assert_eq!(logs_of(&rt), vec!["INT_OK"]);
    rt.unweave_all();
    let _ = fs::remove_dir_all(&dir);

    // 2. 除零断线
    let div0_xir = r#"xir 0.1
unit "m.DivZero"
strand "m.DivZero" @1 {
    state size 0 align 1
    weave @m.DivZero.w frame 4 align 4
}
func @m.DivZero.w(ptr) -> (i32) step {
b0(v0: ptr):
    v1 = iconst.i64 10
    v2 = iconst.i64 0
    v3 = sdiv v1, v2
    v4 = itrunc.i32 v3
    return v4
}
"#;
    let (rt_d, id_d, dir_d) = build_and_run_v5("a2_div0", div0_xir);
    assert_eq!(rt_d.state(id_d), Some(State::Failed));
    let div0_faults = faults_of(&rt_d).join(" | ");
    rt_d.unweave_all();
    let _ = fs::remove_dir_all(&dir_d);

    // 3. 整数溢出断线
    let ovf_xir = r#"xir 0.1
unit "m.Ovf"
strand "m.Ovf" @1 {
    state size 0 align 1
    weave @m.Ovf.w frame 4 align 4
}
func @m.Ovf.w(ptr) -> (i32) step {
b0(v0: ptr):
    v1 = iconst.i64 9223372036854775807
    v2 = iconst.i64 1
    v3 = iadd.s v1, v2
    v4 = itrunc.i32 v3
    return v4
}
"#;
    let (rt_o, id_o, dir_o) = build_and_run_v5("a2_ovf", ovf_xir);
    assert_eq!(rt_o.state(id_o), Some(State::Failed));
    let ovf_faults = faults_of(&rt_o).join(" | ");
    rt_o.unweave_all();
    let _ = fs::remove_dir_all(&dir_o);

    assert!(!div0_faults.is_empty() && !ovf_faults.is_empty());
    assert_ne!(
        div0_faults, ovf_faults,
        "断线日志应能区分除零和整数溢出: div0={div0_faults}, ovf={ovf_faults}"
    );
}

// --- C1 A3: 浮点、取整、转换与越界浮点转整数断线 ---

#[test]
fn c1_a3_floats_conversions_and_out_of_range_f2i_fault() {
    let ok_xir = r#"xir 0.1
unit "m.FltOk"

data @m.ok = "FLT_OK"
data @m.bad = "FLT_BAD"

strand "m.FltOk" @1 {
    state size 0 align 1
    weave @m.FltOk.w frame 4 align 4
}

func @m.FltOk.w(ptr) -> (i32) step {
b0(v0: ptr):
    v1 = fconst.f64 2.5
    v2 = fnearest v1
    v3 = fconst.f64 2.0
    v4 = fcmp.eq v2, v3
    v5 = fconst.f64 nan
    v6 = fcmp.ne v5, v5
    v7 = band v4, v6
    v8 = ftos.i64 v2
    v9 = iconst.i64 2
    v10 = icmp.eq v8, v9
    v11 = band v7, v10
    brif v11, ok, bad
ok:
    v12 = data @m.ok
    v13 = iconst.i64 6
    host.log v12, v13
    v14 = iconst.i32 0
    return v14
bad:
    v15 = data @m.bad
    v16 = iconst.i64 7
    fail v15, v16
}
"#;
    let (rt, id, dir) = build_and_run_v5("a3_flt_ok", ok_xir);
    assert_eq!(rt.state(id), Some(State::Active));
    assert_eq!(logs_of(&rt), vec!["FLT_OK"]);
    rt.unweave_all();
    let _ = fs::remove_dir_all(&dir);

    // 越界浮点转整数（NaN -> i64）应断线并带原因
    let bad_xir = r#"xir 0.1
unit "m.F2IBad"
strand "m.F2IBad" @1 {
    state size 0 align 1
    weave @m.F2IBad.w frame 4 align 4
}
func @m.F2IBad.w(ptr) -> (i32) step {
b0(v0: ptr):
    v1 = fconst.f64 nan
    v2 = ftos.i64 v1
    v3 = itrunc.i32 v2
    return v3
}
"#;
    let (rt_b, id_b, dir_b) = build_and_run_v5("a3_f2i_bad", bad_xir);
    assert_eq!(rt_b.state(id_b), Some(State::Failed));
    assert!(!faults_of(&rt_b).is_empty(), "越界浮点转整数应报告原因并断线");
    rt_b.unweave_all();
    let _ = fs::remove_dir_all(&dir_b);
}

// --- C1 A4: SSA、块参数、后向跳转、乱序块、不可达块、带参 switch、非零条件与 select ---

#[test]
fn c1_a4_ssa_backedge_reordered_blocks_switch_args_and_nonzero_cond() {
    let xir = r#"xir 0.1
unit "m.Cfg"

data @m.ok = "CFG_OK"
data @m.bad = "CFG_BAD"

strand "m.Cfg" @1 {
    state size 0 align 1
    weave @m.Cfg.w frame 4 align 4
}

func @m.Cfg.w(ptr) -> (i32) step {
b0(v0: ptr):
    v1 = iconst.i64 0
    v2 = iconst.i64 0
    jump head(v1, v2)
done(v10: i64):
    v11 = iconst.i64 6
    v12 = icmp.eq v10, v11
    v13 = iconst.i8 5
    v14 = iconst.i64 100
    v15 = iconst.i64 200
    v16 = select v13, v14, v15
    v17 = icmp.eq v16, v14
    v18 = band v12, v17
    v19 = iconst.i32 1
    switch v19, bad, [1: check(v18)]
head(v3: i64, v4: i64):
    v5 = iconst.i64 4
    v6 = icmp.slt v3, v5
    brif v6, body, done(v4)
body:
    v7 = iadd v4, v3
    v8 = iconst.i64 1
    v9 = iadd v3, v8
    jump head(v9, v7)
check(v20: i8):
    brif v20, ok, bad
ok:
    v21 = data @m.ok
    v22 = iconst.i64 6
    host.log v21, v22
    v23 = iconst.i32 0
    return v23
bad:
    v24 = data @m.bad
    v25 = iconst.i64 7
    fail v24, v25
dead:
    v26 = iconst.i32 99
    return v26
}
"#;
    let (rt, id, dir) = build_and_run_v5("a4_cfg", xir);
    assert_eq!(rt.state(id), Some(State::Active));
    assert_eq!(logs_of(&rt), vec!["CFG_OK"]);
    rt.unweave_all();
    let _ = fs::remove_dir_all(&dir);
}

// --- C1 A5: call/call_ptr、多返回值、slot 循环清零、memcmp 无符号比较 ---

#[test]
fn c1_a5_calls_multi_ret_slot_rezero_and_unsigned_memcmp() {
    let xir = r#"xir 0.1
unit "m.Mem"

data @m.ok = "MEM_OK"
data @m.bad = "MEM_BAD"
data @m.b1 = bytes "01"
data @m.b2 = bytes "ff"

strand "m.Mem" @1 {
    state size 0 align 1
    weave @m.Mem.w frame 4 align 4
}

func @m.Mem.pair(i64) -> (i64, i64) {
b0(v0: i64):
    v1 = iconst.i64 10
    v2 = iadd v0, v1
    return v0, v2
}

func @m.Mem.w(ptr) -> (i32) step {
b0(v0: ptr):
    v1 = iconst.i64 5
    v2, v3 = call @m.Mem.pair(v1)
    v4 = func @m.Mem.pair
    v5, v6 = call_ptr (i64) -> (i64, i64) v4(v3)
    v7 = iconst.i64 25
    v8 = icmp.eq v6, v7
    v9 = data @m.b1
    v10 = data @m.b2
    v11 = iconst.i64 1
    v12 = memcmp v9, v10, v11
    v13 = iconst.i32 -1
    v14 = icmp.eq v12, v13
    v15 = band v8, v14
    v16 = memcmp v10, v9, v11
    v17 = iconst.i32 1
    v18 = icmp.eq v16, v17
    v19 = band v15, v18
    v20 = iconst.i64 0
    v21 = memcmp v9, v10, v20
    v22 = iconst.i32 0
    v23 = icmp.eq v21, v22
    v24 = band v19, v23
    jump loop(v20, v24)
loop(v30: i64, v31: i8):
    v32 = iconst.i64 2
    v33 = icmp.slt v30, v32
    brif v33, iter, done(v31)
iter:
    v34 = slot 8, 8
    v35 = load.i64 v34, 0
    v36 = iconst.i64 0
    v37 = icmp.eq v35, v36
    v38 = band v31, v37
    v39 = iconst.i64 123456
    store v39, v34, 0
    v40 = iconst.i64 1
    v41 = iadd v30, v40
    jump loop(v41, v38)
done(v42: i8):
    brif v42, ok, bad
ok:
    v43 = data @m.ok
    v44 = iconst.i64 6
    host.log v43, v44
    v45 = iconst.i32 0
    return v45
bad:
    v46 = data @m.bad
    v47 = iconst.i64 7
    fail v46, v47
}
"#;
    let (rt, id, dir) = build_and_run_v5("a5_mem", xir);
    assert_eq!(rt.state(id), Some(State::Active));
    assert_eq!(logs_of(&rt), vec!["MEM_OK"]);
    rt.unweave_all();
    let _ = fs::remove_dir_all(&dir);
}

// --- C1 A6: 三个手写规范示例均生成 AMD64 COFF 且可链接为 ABI v5 镜像 ---

#[test]
fn c1_a6_spec_xir_examples_produce_coff_and_link_to_v5_images() {
    let dir = temp_dir("a6_examples");
    for name in ["relight.xir", "perf_tuner.xir", "fanout.xir"] {
        let path = workspace_root().join("spec").join("xir-examples").join(name);
        let text = fs::read_to_string(&path).unwrap();
        let unit = x_codegen::read_unit(&text).unwrap();

        let obj = x_codegen::object(&unit).unwrap();
        assert!(
            obj.len() > 20 && obj[0] == 0x64 && obj[1] == 0x86,
            "{name} 应生成 AMD64 COFF"
        );

        let xs = dir.join(format!("{name}.xs"));
        x_codegen::build(&unit, &xs)
            .unwrap_or_else(|e| panic!("{name} 应能链接为 ABI v5 镜像: {e}"));
        assert!(xs.exists() && fs::metadata(&xs).unwrap().len() > 0);
    }
    let _ = fs::remove_dir_all(&dir);
}
