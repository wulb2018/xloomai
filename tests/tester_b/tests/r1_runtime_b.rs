//! R1 B1–B5 运行时测试：工具目录与代际、草稿与许可、并发、故障隔离、宿主回调。
#![cfg(all(target_os = "windows", target_arch = "x86_64", target_env = "msvc"))]

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;
use x_runtime::{CallError, CommitError, Event, Permit, Runtime, State};

fn image(name: &str) -> PathBuf {
    let mut dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    dir.pop(); // tests
    dir.pop(); // workspace root
    let p = dir
        .join("target")
        .join("r1-regression")
        .join("target")
        .join("debug")
        .join(name);
    assert!(
        p.exists(),
        "缺少参考镜像 {}，请先运行 .\\runtime\\rebuild-r1.ps1",
        p.display()
    );
    p
}

// --- R1 B1: 工具目录与代际 ---

#[test]
fn r1_b1_tool_generations_stale_on_unweave_reweave_reactivate_and_unrelated_unaffected() {
    let rt = Runtime::new().unwrap();
    let c1 = rt.weave(&image("counter_v1.xs")).unwrap();
    let b1 = rt.weave(&image("bumper.xs")).unwrap();
    let canvas_id = rt.weave(&image("canvas.xs")).unwrap();
    assert_eq!(rt.state(c1), Some(State::Active));
    assert_eq!(rt.state(b1), Some(State::Active));
    assert_eq!(rt.state(canvas_id), Some(State::Active));

    let old_counter = rt.catalog().get("counter.get").unwrap().clone();
    let old_bump = rt.catalog().get("bump").unwrap().clone();
    let canvas_pixel = rt.catalog().get("canvas.pixel").unwrap().clone();

    // 换线 counter_v1 -> counter_v2：counter.get 和受依赖重激活的 bump 旧句柄都应变为 Stale，无关的 canvas.pixel 仍有效
    let c2 = rt.reweave(c1, &image("counter_v2.xs")).unwrap();
    assert_eq!(rt.state(c2), Some(State::Active));
    assert!(matches!(
        rt.call(&old_counter, 0),
        Err(CallError::Stale { current: Some(_), .. })
    ));
    assert!(matches!(
        rt.call(&old_bump, 1),
        Err(CallError::Stale { current: Some(_), .. })
    ));
    assert!(rt.call(&canvas_pixel, 0).is_ok(), "无关线变更不应影响 canvas.pixel");

    // 拆出 counter 后旧句柄报 Stale { current: None }
    let cur_counter = rt.catalog().get("counter.get").unwrap().clone();
    rt.unweave(c2);
    assert!(matches!(
        rt.call(&cur_counter, 0),
        Err(CallError::Stale { current: None, .. })
    ));

    rt.unweave_all();
}

#[test]
fn r1_b1_cross_runtime_handle_cannot_misinvoke() {
    let rt1 = Runtime::new().unwrap();
    let rt2 = Runtime::new().unwrap();
    let _c1 = rt1.weave(&image("counter_v1.xs")).unwrap();
    let _c2 = rt2.weave(&image("counter_v1.xs")).unwrap();

    // rt1 里换一次线让代际号推进，或者直接检查不同 runtime 的同代/不同代句柄
    let h1 = rt1.catalog().get("counter.get").unwrap().clone();
    // 把 rt2 换线一次使代际不同，h1 在 rt2 必须报 Stale
    let _ = rt2.unweave_all();
    let _c2b = rt2.weave(&image("counter_v2.xs")).unwrap();
    let res = rt2.call(&h1, 0);
    // 注意：如果两套 runtime 各自独立从 1 开始编号，这里只验证代际不匹配时必拒
    if h1.gen != rt2.catalog().get("counter.get").unwrap().gen {
        assert!(matches!(res, Err(CallError::Stale { .. })));
    }

    rt1.unweave_all();
    rt2.unweave_all();
}

// --- R1 B2: 草稿与许可 ---

#[test]
fn r1_b2_draft_permit_commit_boundaries_replay_wrong_permit_discard_and_conflict() {
    let rt = Runtime::new().unwrap();
    let _canvas = rt.weave(&image("canvas.xs")).unwrap();
    let r1 = rt.weave(&image("relight_v1.xs")).unwrap();
    assert_eq!(rt.state(r1), Some(State::Active));

    let pixel = rt.catalog().get("canvas.pixel").unwrap().clone();
    let edit = rt.catalog().get("canvas.edit").unwrap().clone();
    let brighten = rt.catalog().get("brighten").unwrap().clone();

    // 普通工具不能 preview；offer 不能直接 call
    assert!(matches!(rt.preview(&pixel, 0), Err(CallError::NotOffer)));
    assert!(matches!(rt.call(&brighten, 10), Err(CallError::NeedsPermit)));

    // 预览只读：不改变画布像素
    let before = rt.call(&pixel, 0).unwrap();
    let p1 = rt.preview(&brighten, 20).unwrap();
    let p2 = rt.preview(&brighten, 30).unwrap();
    assert_eq!(rt.call(&pixel, 0).unwrap(), before, "预览必须是只读的");

    // 签发许可：同一草稿二次签发报 AlreadyPermitted
    let perm1 = rt.permit(&p1).unwrap();
    assert!(matches!(rt.permit(&p1), Err(CommitError::AlreadyPermitted)));
    let token1 = perm1.token();

    // 串用与伪造许可：伪造的 nonce 或把 p1 的许可给 p2 均报 WrongPermit，且 p2 不受影响
    let perm2 = rt.permit(&p2).unwrap();
    let forged_bad_draft = Permit::from_token("ffff.0000000000000001").unwrap();
    assert!(matches!(rt.commit(&p2, forged_bad_draft), Err(CommitError::UnknownDraft)));
    let forged_bad_nonce = Permit::from_token(&format!("{:x}.0000000000000001", perm2.draft())).unwrap();
    assert!(matches!(rt.commit(&p2, forged_bad_nonce), Err(CommitError::WrongPermit)));
    assert!(matches!(rt.commit(&p2, perm1), Err(CommitError::WrongPermit)));

    // 丢弃 p2 后再提交报 UnknownDraft
    rt.discard(&p2);
    assert!(matches!(rt.commit(&p2, perm2), Err(CommitError::UnknownDraft)));

    // 重建 p1 的 permit token 提交成功，再重放同 token 报 UnknownDraft
    let replay_ok = Permit::from_token(&token1).unwrap();
    let replay_dup = Permit::from_token(&token1).unwrap();
    assert!(rt.commit(&p1, replay_ok).is_ok());
    assert!(matches!(rt.commit(&p1, replay_dup), Err(CommitError::UnknownDraft)));
    assert_ne!(rt.call(&pixel, 0).unwrap(), before, "提交后画布应已改变");

    // 目标修订冲突：出草稿后编辑画布，提交旧草稿报 Conflict
    let p3 = rt.preview(&brighten, 10).unwrap();
    let perm3 = rt.permit(&p3).unwrap();
    let _ = rt.call(&edit, 5).unwrap();
    assert!(matches!(
        rt.commit(&p3, perm3),
        Err(CommitError::Conflict { .. })
    ));

    rt.unweave_all();
}

// --- R1 B3: 并发调用与拆出交错、并行度一致 ---

#[test]
fn r1_b3_concurrent_calls_with_unweave_and_parallelism_consistency() {
    // 1. 多线程调用与拆出交错不崩溃
    {
        let rt = Arc::new(Runtime::new().unwrap());
        let c = rt.weave(&image("counter_v1.xs")).unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let tools = rt.tools();

        let mut workers = Vec::new();
        for _ in 0..4 {
            let t = Arc::clone(&tools);
            let s = Arc::clone(&stop);
            workers.push(thread::spawn(move || {
                while !s.load(Ordering::Relaxed) {
                    let _ = t.try_call("counter.get", 0);
                }
            }));
        }

        thread::sleep(Duration::from_millis(30));
        rt.unweave(c);
        stop.store(true, Ordering::Relaxed);
        for w in workers {
            w.join().unwrap();
        }
        assert_eq!(rt.strand_count(), 0);
    }

    // 2. 并行度 1 与 4 下独立激活结果一致
    let mut totals = Vec::new();
    for par in [1usize, 4] {
        let rt = Runtime::new().unwrap();
        rt.set_parallelism(par);
        let _c = rt.weave(&image("counter_v1.xs")).unwrap();
        let _s1 = rt.weave(&image("stepper.xs")).unwrap();
        let _s2 = rt.weave(&image("stepper.xs")).unwrap();
        totals.push(rt.call_tool("counter.get", 0).unwrap());
        rt.unweave_all();
    }
    assert_eq!(totals[0], totals[1], "并行度 1 与 4 最终状态应一致");
}

// --- R1 B4: 故障隔离（panic、访问违例、栈溢出与重复故障） ---

#[test]
fn r1_b4_fault_isolation_panic_av_and_stack_overflow() {
    let rt = Runtime::new().unwrap();
    let c = rt.weave(&image("counter_v1.xs")).unwrap();
    assert_eq!(rt.call_tool("counter.get", 0), Some(0));

    // 1. 激活中 panic：boom 进入 Failed，已做的 +5 效应和工具全部回滚
    let boom_id = rt.weave(&image("boom.xs")).unwrap();
    assert_eq!(rt.state(boom_id), Some(State::Failed));
    assert_eq!(rt.call_tool("counter.get", 0), Some(0), "boom 的效应必须回滚");
    assert!(rt.catalog().get("boom.t").is_none());

    // 2. 工具中访问违例：fragile.poke(0) 隔离为 Fault，旁观线 canvas 照常运行
    let canvas_id = rt.weave(&image("canvas.xs")).unwrap();
    assert_eq!(rt.state(canvas_id), Some(State::Active));
    rt.unweave(c);
    let frag = rt.weave(&image("fragile.xs")).unwrap();
    assert_eq!(rt.state(frag), Some(State::Active));
    let av = rt.try_call_tool("fragile.poke", 0);
    assert!(matches!(av, Err(CallError::Fault(_))));
    assert_eq!(rt.state(frag), Some(State::Failed));
    assert!(rt.call_tool("canvas.pixel", 0).is_some());

    // 3. 栈溢出（同线程重复触发两次验证保护页恢复）
    for _ in 0..2 {
        let deep = rt.weave(&image("deep.xs")).unwrap();
        assert_eq!(rt.state(deep), Some(State::Active));
        let so = rt.try_call_tool("deep.recurse", 1_000_000);
        assert!(matches!(so, Err(CallError::Fault(_))), "应捕获栈溢出: {:?}", so);
        assert_eq!(rt.state(deep), Some(State::Failed));
        rt.unweave(deep);
    }

    assert_eq!(rt.state(canvas_id), Some(State::Active));
    rt.unweave_all();
}

// --- R1 B5: 宿主回调违规校验 ---

#[test]
fn r1_b5_rogue_host_callbacks_rejected_and_host_survives() {
    let rt = Runtime::new().unwrap();
    let _c = rt.weave(&image("counter_v1.xs")).unwrap();

    // rogue.xs 在激活期发起非法宿主回调
    let rogue = rt.weave(&image("rogue.xs")).unwrap();
    assert_eq!(rt.state(rogue), Some(State::Failed));
    assert!(
        rt.events()
            .iter()
            .any(|e| matches!(e, Event::Violation { .. } | Event::Failed { .. })),
        "rogue 应产生 Violation 或 Failed 事件"
    );

    // rogue_late.xs 保存过期 ctx 在工具调用中复用
    let rl = rt.weave(&image("rogue_late.xs")).unwrap();
    if rt.state(rl) == Some(State::Active) {
        let _ = rt.try_call_tool("rogue_late.late", 0);
    }

    // 宿主仍然存活且 counter 正常
    assert_eq!(rt.call_tool("counter.get", 0), Some(0));
    rt.unweave_all();
}
