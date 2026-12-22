//! M6 MB3–MB10 Windows x64 MSVC 宿主共享内存膜测试。
#![cfg(target_arch = "x86_64")]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use x_membrane::Segment;
use x_runtime::{Access, Event, Field, Plan, Runtime, State};

fn workspace_root() -> PathBuf {
    let mut dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    dir.pop(); // tests
    dir.pop(); // workspace root
    dir
}

fn x_bin() -> PathBuf {
    if let Ok(target_dir) = std::env::var("CARGO_TARGET_DIR") {
        let p = PathBuf::from(target_dir).join("debug").join(format!("x{}", std::env::consts::EXE_SUFFIX));
        if p.exists() {
            return p;
        }
    }
    workspace_root().join("target").join("debug").join(format!("x{}", std::env::consts::EXE_SUFFIX))
}

fn temp_dir(name: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("x_tester_b_m6_host_{}_{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).expect("create temp dir");
    p
}

fn build_x(src: &Path, out: &Path, extra: &[&str]) {
    let x = x_bin();
    assert!(x.exists(), "请先构建 x: {:?}", x);
    let res = Command::new(&x)
        .arg("build")
        .arg(src)
        .arg("--out")
        .arg(out)
        .args(extra)
        .output()
        .expect("run x build");
    assert_eq!(
        res.status.code(),
        Some(0),
        "x build {:?} 失败:\nstdout={}\nstderr={}",
        src,
        String::from_utf8_lossy(&res.stdout),
        String::from_utf8_lossy(&res.stderr)
    );
}

fn unique_shm(tag: &str) -> String {
    format!("x_mb_host_{tag}_{}", std::process::id())
}

// --- MB3: 缺失、容量差 1 字节、未用末字段越界均在织入前失败，36 字节成功，失败无残留 ---

#[test]
fn m6_mb3_capacity_and_missing_segment_checks() {
    let dir = temp_dir("mb3");
    let shm = unique_shm("mb3");
    let src = dir.join("cap.x");
    // 最后一个字段 unused_vol 在偏移 32（4 字节 -> 需要 36 字节），织入体里故意不读也不写它
    fs::write(
        &src,
        format!(
            r#"/// 36 字节膜。
membrane CapMem @1 {{
    from shared "Local\\{shm}"
    field mode: U8 at 4 write
    field fps: F32 at 8 read
    field unused_vol: F32 at 32 write layered
}}

/// 只用 mode 的线。
strand CapStrand @1 {{
    need e: CapMem@1
    weave {{
        e.mode <~ 7
    }}
}}
"#
        ),
    )
    .unwrap();
    let out_dir = dir.join("out");
    build_x(&src, &out_dir, &[]);
    let xs = out_dir.join("cap.CapStrand.xs");

    let rt = Runtime::new().unwrap();

    // 1. 共享区缺失 -> 织入成功并停在 Inactive（需求单 034），随后拆出
    let id_missing = rt.weave(&xs).expect("共享区缺失时应织入成功并等待");
    assert_eq!(rt.state(id_missing), Some(State::Inactive));
    rt.unweave(id_missing);

    // 2. 容量只差 1 字节（35 字节），且越界的是未使用字段 -> 失败
    {
        let _seg35 = Segment::create(&shm, 35).unwrap();
        assert!(rt.weave(&xs).is_err(), "35 字节（末字段未用但越界）应织入失败");
    }
    // 失败后无残留占用，可以立刻用 36 字节重建并成功织入
    let seg36 = Segment::create(&shm, 36).expect("失败后应无残留占用，可用 36 字节重建");
    let id = rt.weave(&xs).expect("36 字节应织入成功");
    assert_eq!(rt.state(id), Some(State::Active));

    let mut b = [0u8; 1];
    seg36.read(4, &mut b).unwrap();
    assert_eq!(b[0], 7);

    rt.unweave_all();
    seg36.read(4, &mut b).unwrap();
    assert_eq!(b[0], 0, "拆出后应复原 mode=0");
}

// --- MB4: 自然对齐标量与 distinct、相邻字节不变、并发读写无撕裂 ---

#[test]
fn m6_mb4_scalars_distinct_no_neighbor_clobber_and_no_tearing() {
    let dir = temp_dir("mb4");
    let shm = unique_shm("mb4");
    let src = dir.join("scalars.x");
    fs::write(
        &src,
        format!(
            r#"/// 区分类型。
distinct Tag = U16

/// 标量膜。
membrane ScalarMem @1 {{
    from shared "Local\\{shm}"
    field u8_val: U8 at 1 write
    field tag_val: Tag at 4 write
    field f64_val: F64 at 8 write
    field u64_val: U64 at 16 write
}}

/// 标量读写线。
strand ScalarStrand @1 {{
    need m: ScalarMem@1
    weave {{
        m.u8_val <~ 42
        m.tag_val <~ Tag(0x1234)
        m.f64_val <~ 3.5
        m.u64_val <~ 1234567890123456789
    }}
}}
"#
        ),
    )
    .unwrap();
    let out_dir = dir.join("out");
    build_x(&src, &out_dir, &[]);
    let xs = out_dir.join("scalars.ScalarStrand.xs");

    let seg = Segment::create(&shm, 32).unwrap();
    // 在相邻保护字节写入 0xAA，检查写入目标字段时不改动相邻字节
    seg.write(0, &[0xAA]).unwrap();
    seg.write(2, &[0xAA, 0xAA]).unwrap();
    seg.write(6, &[0xAA, 0xAA]).unwrap();
    seg.write(24, &[0xAA; 8]).unwrap();

    let rt = Runtime::new().unwrap();
    let id = rt.weave(&xs).unwrap();
    assert_eq!(rt.state(id), Some(State::Active));

    let mut all = [0u8; 32];
    seg.read(0, &mut all).unwrap();
    assert_eq!(all[0], 0xAA, "偏移 0 相邻字节不应变化");
    assert_eq!(all[1], 42);
    assert_eq!(&all[2..4], &[0xAA, 0xAA]);
    assert_eq!(u16::from_le_bytes(all[4..6].try_into().unwrap()), 0x1234);
    assert_eq!(&all[6..8], &[0xAA, 0xAA]);
    assert_eq!(f64::from_le_bytes(all[8..16].try_into().unwrap()), 3.5);
    assert_eq!(u64::from_le_bytes(all[16..24].try_into().unwrap()), 1234567890123456789);
    assert_eq!(&all[24..32], &[0xAA; 8]);

    rt.unweave_all();

    // 并发同宽读写 U64 不出现撕裂值
    let seg_w = Arc::new(Segment::open(&shm, true).unwrap());
    let seg_r = Arc::new(Segment::open(&shm, false).unwrap());
    let stop = Arc::new(AtomicBool::new(false));
    let v1 = 0x1111_2222_3333_4444u64;
    let v2 = 0xAAAA_BBBB_CCCC_DDDDu64;
    seg_w.write(16, &v1.to_le_bytes()).unwrap();

    let stop_w = stop.clone();
    let writer = thread::spawn(move || {
        for i in 0..20_000u32 {
            let v = if i % 2 == 0 { v1 } else { v2 };
            seg_w.write(16, &v.to_le_bytes()).unwrap();
        }
        stop_w.store(true, Ordering::Release);
    });
    while !stop.load(Ordering::Acquire) {
        let mut b = [0u8; 8];
        seg_r.read(16, &mut b).unwrap();
        let got = u64::from_le_bytes(b);
        assert!(got == v1 || got == v2, "检测到撕裂值: 0x{got:016x}");
    }
    writer.join().unwrap();
}

// --- MB5: Bool 规范化（原区不变）、嵌套记录与泛型记录整体写入与复原 ---

#[test]
fn m6_mb5_bool_normalization_and_nested_generic_record_roundtrip() {
    let dir = temp_dir("mb5");
    let shm = unique_shm("mb5");
    let src = dir.join("bools.x");
    fs::write(
        &src,
        format!(
            r#"/// 泛型双布尔记录。
record Pair[T] {{
    a: T
    b: T
}}

/// 嵌套状态。
record StateRec {{
    flags: Pair[Bool]
    code: U16
}}

/// 布尔与记录测试膜。
membrane BoolMem @1 {{
    from shared "Local\\{shm}"
    field src_flag: Bool at 0 read
    field dst_flag: Bool at 1 write
    field src_rec: StateRec at 4 read
    field dst_rec: StateRec at 8 write
}}

/// 读副本规范化并写回目标槽。
strand BoolNorm @1 {{
    need m: BoolMem@1
    weave {{
        const f = m.src_flag
        m.dst_flag <~ f
        const r = m.src_rec
        m.dst_rec <~ r
    }}
}}
"#
        ),
    )
    .unwrap();
    let out_dir = dir.join("out");
    build_x(&src, &out_dir, &[]);
    let xs = out_dir.join("bools.BoolNorm.xs");

    let seg = Segment::create(&shm, 16).unwrap();
    // src_flag = 255, src_rec = { flags: { a: 2, b: 255 }, code: 0x0506 }
    // dst_rec 原先放非零旧字节 [0x77, 0x88, 0x99, 0xAA]，验证拆出后复原
    seg.write(0, &[255]).unwrap();
    seg.write(1, &[0x55]).unwrap();
    seg.write(4, &[2, 255, 0x06, 0x05]).unwrap();
    seg.write(8, &[0x77, 0x88, 0x99, 0xAA]).unwrap();

    let rt = Runtime::new().unwrap();
    let id = rt.weave(&xs).unwrap();
    assert_eq!(rt.state(id), Some(State::Active));

    let mut mem = [0u8; 16];
    seg.read(0, &mut mem).unwrap();
    // 原区未改动
    assert_eq!(mem[0], 255, "原区 src_flag 不应被改写");
    assert_eq!(&mem[4..8], &[2, 255, 0x06, 0x05], "原区 src_rec 不应被改写");
    // 写入的副本已规范化为 1
    assert_eq!(mem[1], 1, "dst_flag 副本应规范化为 1");
    assert_eq!(&mem[8..12], &[1, 1, 0x06, 0x05], "dst_rec 中嵌套 Bool 应规范化为 1");

    rt.unweave_all();
    seg.read(0, &mut mem).unwrap();
    assert_eq!(mem[1], 0x55, "拆出后 dst_flag 应复原原非零字节");
    assert_eq!(&mem[8..12], &[0x77, 0x88, 0x99, 0xAA], "拆出后 dst_rec 应复原原字节");
}

// --- MB6: 物理范围独占冲突 X0820（别名、不同端口名、独占+layered、部分重叠）、不同区同名共存、读者共存 ---

#[test]
fn m6_mb6_physical_range_conflicts_and_coexistence() {
    let dir = temp_dir("mb6");
    let shm_a = unique_shm("mb6_a");
    let shm_b = unique_shm("mb6_b");
    let src = dir.join("conflict.x");
    fs::write(
        &src,
        format!(
            r#"/// 膜 A（带 Local\ 前缀）。
membrane MemA @1 {{
    from shared "Local\\{shm_a}"
    field x: U64 at 0 write
}}

/// 膜 A 别名（不带 Local\ 前缀，不同字段名，部分重叠 [4, 8)）。
membrane MemAAlias @1 {{
    from shared "{shm_a}"
    field y: U32 at 4 write
}}

/// 膜 A 分层版（与独占冲突）。
membrane MemALayered @1 {{
    from shared "{shm_a}"
    field x: U64 at 0 write layered
}}

/// 膜 A 只读版（与写者共存）。
membrane MemARead @1 {{
    from shared "{shm_a}"
    field x: U64 at 0 read
}}

/// 膜 B（不同共享区，同名字段 x 可共存）。
membrane MemB @1 {{
    from shared "Local\\{shm_b}"
    field x: U64 at 0 write
}}

/// 独占写者 1。
strand W1 @1 {{
    need p1: MemA@1
    weave {{
        p1.x <~ 11
    }}
}}

/// 别名 + 部分重叠写者 2。
strand W2 @1 {{
    need p2: MemAAlias@1
    weave {{
        p2.y <~ 22
    }}
}}

/// 分层写者（与独占冲突）。
strand WLayered @1 {{
    need p3: MemALayered@1
    weave {{
        p3.x <~ 33
    }}
}}

/// 只读线。
strand Reader @1 {{
    need r: MemARead@1
    weave {{
        const v = r.x
        log("\{{v}}")
    }}
}}

/// 另一个共享区的同名字段写者。
strand OtherShm @1 {{
    need b: MemB@1
    weave {{
        b.x <~ 99
    }}
}}
"#
        ),
    )
    .unwrap();
    let out_dir = dir.join("out");
    build_x(&src, &out_dir, &[]);

    let _seg_a = Segment::create(&shm_a, 16).unwrap();
    let _seg_b = Segment::create(&shm_b, 16).unwrap();

    let rt = Runtime::new().unwrap();
    let w1 = rt.weave(&out_dir.join("conflict.W1.xs")).unwrap();
    assert_eq!(rt.state(w1), Some(State::Active));

    // 别名 + 部分重叠 -> X0820
    let err_overlap = rt.weave(&out_dir.join("conflict.W2.xs")).unwrap_err();
    assert!(err_overlap.contains("X0820"), "别名/部分重叠应报 X0820，实际: {err_overlap}");

    // 独占 + layered 混用 -> X0820
    let err_mix = rt.weave(&out_dir.join("conflict.WLayered.xs")).unwrap_err();
    assert!(err_mix.contains("X0820"), "独占与 layered 混用应报 X0820，实际: {err_mix}");

    // 读者与写者共存
    let r = rt.weave(&out_dir.join("conflict.Reader.xs")).expect("读者应与写者共存");
    assert_eq!(rt.state(r), Some(State::Active));

    // 不同共享区的同名字段共存
    let b = rt.weave(&out_dir.join("conflict.OtherShm.xs")).expect("不同共享区同名字段应共存");
    assert_eq!(rt.state(b), Some(State::Active));

    rt.unweave_all();
}

// --- MB7: layered 叠层（不同端口名、抽走中间/顶层/反向拆出、嵌套 trial、外部接管） ---

#[test]
fn m6_mb7_layered_stack_unweave_orders_and_nested_trial() {
    let dir = temp_dir("mb7");
    let shm = unique_shm("mb7");
    let src = dir.join("layered.x");
    fs::write(
        &src,
        format!(
            r#"/// 分层膜。
membrane Mix @1 {{
    from shared "Local\\{shm}"
    field vol: F32 at 0 write layered
}}

/// 底层线（含嵌套 trial 失败复原 + 重复写）。
strand Base @1 {{
    need mixer: Mix@1
    weave {{
        mixer.vol <~ 0.7
        trial {{
            mixer.vol <~ 0.2
            require false
        }} otherwise {{
            log("reverted inner trial")
        }}
        mixer.vol <~ 0.5
    }}
}}

/// 顶层线（用不同端口名 audio）。
strand Top @1 {{
    need audio: Mix@1
    weave {{
        audio.vol <~ 0.1
    }}
}}
"#
        ),
    )
    .unwrap();
    let out_dir = dir.join("out");
    build_x(&src, &out_dir, &[]);
    let base_xs = out_dir.join("layered.Base.xs");
    let top_xs = out_dir.join("layered.Top.xs");

    let seg = Segment::create(&shm, 16).unwrap();
    let read_f32 = |s: &Segment| -> f32 {
        let mut b = [0u8; 4];
        s.read(0, &mut b).unwrap();
        f32::from_le_bytes(b)
    };

    // 1. 先抽走中间层 Base，保留顶层 Top (0.1)；再抽走 Top，恢复原始 0.9
    seg.write(0, &0.9f32.to_le_bytes()).unwrap();
    let rt = Runtime::new().unwrap();
    let id_base = rt.weave(&base_xs).unwrap();
    assert!((read_f32(&seg) - 0.5).abs() < 1e-6);
    let id_top = rt.weave(&top_xs).unwrap();
    assert!((read_f32(&seg) - 0.1).abs() < 1e-6);

    rt.unweave(id_base);
    assert!((read_f32(&seg) - 0.1).abs() < 1e-6, "抽走中间层应保留顶层 0.1");
    rt.unweave(id_top);
    assert!((read_f32(&seg) - 0.9).abs() < 1e-6, "全部拆出后应恢复 0.9");

    // 2. 反向拆出：先拆 Top 回到 Base (0.5)，再拆 Base 回到 0.9
    let id_base = rt.weave(&base_xs).unwrap();
    let id_top = rt.weave(&top_xs).unwrap();
    rt.unweave(id_top);
    assert!((read_f32(&seg) - 0.5).abs() < 1e-6, "拆出顶层应回到中间层 0.5");
    rt.unweave(id_base);
    assert!((read_f32(&seg) - 0.9).abs() < 1e-6, "再拆中间层应回到 0.9");
}

// --- MB8: 外部写入触发 Drift（检查线号与字段名），无改动无 Drift，换线失败回滚 ---

#[test]
fn m6_mb8_drift_detection_and_reweave_rollback() {
    let dir = temp_dir("mb8");
    let shm = unique_shm("mb8");
    let src = dir.join("drift.x");
    fs::write(
        &src,
        format!(
            r#"/// 漂移测试膜。
membrane DriftMem @1 {{
    from shared "Local\\{shm}"
    field mode: U8 at 0 write
}}

/// 写入 mode=1。
strand Writer @1 {{
    need eng: DriftMem@1
    weave {{
        eng.mode <~ 1
    }}
}}
"#
        ),
    )
    .unwrap();
    let out_dir = dir.join("out");
    build_x(&src, &out_dir, &[]);
    let xs = out_dir.join("drift.Writer.xs");

    let seg = Segment::create(&shm, 8).unwrap();
    let rt = Runtime::new().unwrap();

    // 1. 无外部改动 -> 复原为 0 且无 Drift 事件
    let id1 = rt.weave(&xs).unwrap();
    let _ = rt.events();
    rt.unweave(id1);
    let evs1 = rt.events();
    assert!(
        !evs1.iter().any(|e| matches!(e, Event::Drift { .. })),
        "无外部改动不应产生 Drift: {evs1:?}"
    );
    let mut b = [0u8; 1];
    seg.read(0, &mut b).unwrap();
    assert_eq!(b[0], 0);

    // 2. 外部修改为 9 -> 拆出保留 9 并产生带线号与字段名的 Drift
    let id2 = rt.weave(&xs).unwrap();
    let _ = rt.events();
    seg.write(0, &[9]).unwrap();
    rt.unweave(id2);
    let evs2 = rt.events();
    let drift_ok = evs2.iter().any(|e| {
        matches!(e, Event::Drift { id, field } if *id == id2 && field.contains("mode"))
    });
    assert!(drift_ok, "外部改写后应产生匹配 id2 和 mode 的 Drift 事件，实际: {evs2:?}");
    seg.read(0, &mut b).unwrap();
    assert_eq!(b[0], 9, "Drift 时应保留外部新值 9");

    // 3. reweave 失败回滚后，共享区仍保持有效且可继续访问
    seg.write(0, &[0]).unwrap();
    let id3 = rt.weave(&xs).unwrap();
    assert!(rt.reweave(id3, &dir.join("missing.xs")).is_err());
    assert_eq!(rt.state(id3), Some(State::Active));
    rt.unweave_all();
    seg.read(0, &mut b).unwrap();
    assert_eq!(b[0], 0);
}

// --- MB9 & MB10: ABI v5/v6 共享区、Plan::write 手工绑定兼容与宽度错误拒绝、大量反复织入拆出 ---

#[test]
fn m6_mb9_mb10_v5_v6_plan_bindings_and_stress_recreate() {
    let dir = temp_dir("mb9_mb10");
    let shm = unique_shm("mb9_mb10");
    let src = dir.join("v56.x");
    fs::write(
        &src,
        format!(
            r#"/// v5/v6 测试膜。
membrane M @1 {{
    from shared "Local\\{shm}"
    field n: U32 at 0 write
}}

/// 写入 n=77。
strand S @1 {{
    need m: M@1
    weave {{
        m.n <~ 77
    }}
}}
"#
        ),
    )
    .unwrap();

    let out_v6 = dir.join("v6");
    let out_v5 = dir.join("v5");
    build_x(&src, &out_v6, &[]);
    build_x(&src, &out_v5, &["--xir", "0.1"]);
    let xs_v6 = out_v6.join("v56.S.xs");
    let xs_v5 = out_v5.join("v56.S.xs");

    let rt = Runtime::new().unwrap();

    // 1. v5 和 v6 都能用实际共享区
    for (tag, xs) in [("v6", &xs_v6), ("v5", &xs_v5)] {
        let seg = Segment::create(&shm, 16).unwrap();
        let id = rt.weave(xs).unwrap_or_else(|e| panic!("{tag} weave 失败: {e}"));
        let mut b = [0u8; 4];
        seg.read(0, &mut b).unwrap();
        assert_eq!(u32::from_le_bytes(b), 77, "{tag} 应写入 77");
        rt.unweave(id);
        seg.read(0, &mut b).unwrap();
        assert_eq!(u32::from_le_bytes(b), 0, "{tag} 拆出应复原 0");
    }

    // 2. Plan::write 手工绑定（正确宽度 4 字节成功，错误宽度 8 字节被拒绝）
    let good_field = Field::new("m.n", Access::Exclusive, [0u8; 4]);
    let id_plan = rt.weave_with(&xs_v6, &Plan::default().write(good_field.clone())).unwrap();
    assert_eq!(u32::from_le_bytes(good_field.read().try_into().unwrap()), 77);
    rt.unweave(id_plan);
    assert_eq!(u32::from_le_bytes(good_field.read().try_into().unwrap()), 0);

    let bad_field = Field::new("m.n", Access::Exclusive, [0u8; 8]);
    assert!(
        rt.weave_with(&xs_v6, &Plan::default().write(bad_field)).is_err(),
        "显式绑定宽度错误（8 != 4）应被拒绝"
    );

    // 3. MB10: 反复织入、失败、拆出、关闭，最后用不同容量重建
    for round in 0..25usize {
        let cap = 16 + (round % 5) * 8;
        let seg = Segment::create(&shm, cap).unwrap();
        let id = rt.weave(&xs_v6).unwrap();
        rt.unweave(id);
        drop(seg);
        // 缺失时织入停在 Inactive，拆出后无残留
        let id_missing = rt.weave(&xs_v6).expect("缺失时应织入并等待");
        assert_eq!(rt.state(id_missing), Some(State::Inactive));
        rt.unweave(id_missing);
    }
    let final_seg = Segment::create(&shm, 128).expect("压测后可用新容量 128 重建");
    assert_eq!(final_seg.size(), 128);
}
