//! R2 A1–A3 Windows 运行时集成测试（x_runtime: 队列串行化、拆出/换线/故障、嵌套 trial 与 execute）。
#![cfg(all(target_os = "windows", target_arch = "x86_64", target_env = "msvc"))]

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Barrier, Mutex};
use std::thread;
use std::time::Duration;
use x_runtime::{CallError, CommitError, Event, QueueError, Runtime, State};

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

// --- R2 A1: 同激活工具/草稿/提交/execute 共用 FIFO；其他线可继续；未完成织入前目录不可见 ---

#[test]
fn r2_a1_fifo_shared_between_tools_draft_commit_and_execute_while_other_strand_runs() {
    let rt = Arc::new(Runtime::new().unwrap());
    let canvas_id = rt.weave(&image("canvas.xs")).unwrap();
    let relight_id = rt.weave(&image("relight_v1.xs")).unwrap();
    let counter_id = rt.weave(&image("counter_v1.xs")).unwrap();
    assert_eq!(rt.state(canvas_id), Some(State::Active));
    assert_eq!(rt.state(relight_id), Some(State::Active));
    assert_eq!(rt.state(counter_id), Some(State::Active));

    let cat = rt.catalog();
    let pixel = cat.get("canvas.pixel").unwrap().clone();
    let brighten = cat.get("brighten").unwrap().clone();
    let counter_get = cat.get("counter.get").unwrap().clone();

    let order = Arc::new(Mutex::new(Vec::<&'static str>::new()));
    let entered_exec = Arc::new(Barrier::new(2));
    let release_exec = Arc::new(Barrier::new(2));

    // 1. 在 canvas 上占住 execute 执行权
    let rt1 = Arc::clone(&rt);
    let ord1 = Arc::clone(&order);
    let ent1 = Arc::clone(&entered_exec);
    let rel1 = Arc::clone(&release_exec);
    let t_exec = thread::spawn(move || {
        rt1.execute(canvas_id, |_fx| -> Result<(), ()> {
            ord1.lock().unwrap().push("exec_start");
            ent1.wait();
            rel1.wait();
            ord1.lock().unwrap().push("exec_end");
            Ok(())
        })
        .unwrap()
        .unwrap();
    });

    entered_exec.wait();

    // 2. 其他线（counter）在 canvas 阻塞期间可以继续执行
    let c_val = rt.call(&counter_get, 0).expect("其他线不应被阻塞");
    assert_eq!(c_val, 0);

    // 3. 在 canvas 上排队调用工具 canvas.pixel
    let rt2 = Arc::clone(&rt);
    let ord2 = Arc::clone(&order);
    let pixel2 = pixel.clone();
    let t_tool = thread::spawn(move || {
        let v = rt2.call(&pixel2, 0).unwrap();
        ord2.lock().unwrap().push("tool_done");
        v
    });
    thread::sleep(Duration::from_millis(30));

    // 4. 在 relight 上排队做 preview/permit/commit（独立于 canvas 的队列，可完成）
    let preview = rt.preview(&brighten, 10).unwrap();
    let permit = rt.permit(&preview).unwrap();
    let _committed = rt.commit(&preview, permit).unwrap();

    // 确认 canvas 的 tool 仍在等待 exec 释放
    assert_eq!(*order.lock().unwrap(), vec!["exec_start"]);

    // 放行 exec
    release_exec.wait();
    t_exec.join().unwrap();
    let _ = t_tool.join().unwrap();

    assert_eq!(
        *order.lock().unwrap(),
        vec!["exec_start", "exec_end", "tool_done"],
        "同一激活的 execute 与工具必须按 FIFO 串行执行"
    );

    rt.unweave_all();
}

#[test]
fn r2_a1_invisible_before_activation_finishes_and_early_call_does_not_block() {
    let rt = Runtime::new().unwrap();
    let _counter = rt.weave(&image("counter_v1.xs")).unwrap();
    let _gate = rt.weave(&image("gate.xs")).unwrap();
    let waiter_id = rt.weave(&image("waiter.xs")).unwrap();

    // waiter 正在 PENDING，尚未 Active
    assert_eq!(rt.state(waiter_id), Some(State::Loading));
    assert!(rt.has_pending());
    assert!(
        rt.catalog().get("waiter.ok").is_none(),
        "织入完成前工具目录不得可见"
    );
    // 提前 execute 也应立即被拒，不得阻塞发布后的首次调用
    assert_eq!(
        rt.execute(waiter_id, |_| -> Result<(), ()> { Ok(()) }).err(),
        Some(QueueError::Unavailable)
    );

    // 放行 gate，让 waiter 完成激活
    rt.call_tool("gate.open", 0).unwrap();
    assert!(rt.run_until(Duration::from_secs(2), |r| {
        r.state(waiter_id) == Some(State::Active)
    }));

    // 发布后首个调用应立即成功
    let ok_ref = rt.catalog().get("waiter.ok").expect("激活后工具应可见").clone();
    assert_eq!(rt.call(&ok_ref, 0).unwrap(), 100);
    assert_eq!(
        rt.execute(waiter_id, |_| -> Result<i32, ()> { Ok(7) }),
        Ok(Ok(7))
    );

    rt.unweave_all();
}

// --- R2 A2: 拆出、换线与故障 ---

#[test]
fn r2_a2_unweave_rejects_queued_and_waits_for_inflight_before_undo() {
    let rt = Arc::new(Runtime::new().unwrap());
    let counter_id = rt.weave(&image("counter_v1.xs")).unwrap();
    let get_ref = rt.catalog().get("counter.get").unwrap().clone();

    let inflight_finished = Arc::new(AtomicBool::new(false));
    let undo_saw_inflight_done = Arc::new(AtomicBool::new(false));
    let entered = Arc::new(Barrier::new(2));
    let release = Arc::new(Barrier::new(2));

    // 先登记一个宿主逆操作，检查执行逆操作时在途调用是否已结束
    let fin_chk = Arc::clone(&inflight_finished);
    let undo_chk = Arc::clone(&undo_saw_inflight_done);
    rt.execute(counter_id, move |fx| -> Result<(), ()> {
        fx.record(move || {
            undo_chk.store(fin_chk.load(Ordering::SeqCst), Ordering::SeqCst);
        });
        Ok(())
    })
    .unwrap()
    .unwrap();

    // 线程 1 持有 execute
    let rt1 = Arc::clone(&rt);
    let ent1 = Arc::clone(&entered);
    let rel1 = Arc::clone(&release);
    let fin1 = Arc::clone(&inflight_finished);
    let t_inflight = thread::spawn(move || {
        rt1.execute(counter_id, |_| -> Result<(), ()> {
            ent1.wait();
            rel1.wait();
            fin1.store(true, Ordering::SeqCst);
            Ok(())
        })
        .unwrap()
        .unwrap();
    });
    entered.wait();

    // 线程 2 排队调用工具
    let rt2 = Arc::clone(&rt);
    let tool2 = get_ref.clone();
    let t_queued = thread::spawn(move || rt2.call(&tool2, 0));
    thread::sleep(Duration::from_millis(30));

    // 线程 3 发起拆出：会关闭队列（唤醒拒绝线程 2），并等待线程 1 结束后再撤销
    let rt3 = Arc::clone(&rt);
    let t_unweave = thread::spawn(move || {
        rt3.unweave(counter_id);
    });

    // 线程 2 应在线程 1 放行前就被唤醒并拒绝
    let queued_res = t_queued.join().unwrap();
    assert!(
        matches!(
            queued_res,
            Err(CallError::Stale { .. } | CallError::Missing)
        ),
        "拆出时已排队请求应被拒绝，实际: {:?}",
        queued_res
    );

    // 放行在途调用
    release.wait();
    t_inflight.join().unwrap();
    t_unweave.join().unwrap();

    assert!(
        undo_saw_inflight_done.load(Ordering::SeqCst),
        "在途调用结束前不得执行逆操作"
    );
}

#[test]
fn r2_a2_reweave_rejects_old_handle_and_new_generation_works() {
    let rt = Runtime::new().unwrap();
    let canvas_id = rt.weave(&image("canvas.xs")).unwrap();
    let r1_id = rt.weave(&image("relight_v1.xs")).unwrap();
    assert_eq!(rt.state(canvas_id), Some(State::Active));
    assert_eq!(rt.state(r1_id), Some(State::Active));

    let old_brighten = rt.catalog().get("brighten").unwrap().clone();
    let old_preview = rt.preview(&old_brighten, 5).unwrap();
    let old_permit = rt.permit(&old_preview).unwrap();

    // 换线到 relight_v2
    let r2_id = rt.reweave(r1_id, &image("relight_v2.xs")).unwrap();
    assert_eq!(rt.state(r2_id), Some(State::Active));

    // 旧句柄与旧草稿不得进入新版本
    assert!(matches!(
        rt.preview(&old_brighten, 5),
        Err(CallError::Stale { .. })
    ));
    assert!(matches!(
        rt.commit(&old_preview, old_permit),
        Err(CommitError::Stale { .. } | CommitError::UnknownDraft)
    ));

    // 新句柄正常工作
    let new_brighten = rt.catalog().get("brighten").unwrap().clone();
    let new_preview = rt.preview(&new_brighten, 5).unwrap();
    let new_permit = rt.permit(&new_preview).unwrap();
    assert!(rt.commit(&new_preview, new_permit).is_ok());

    rt.unweave_all();
}

#[test]
fn r2_a2_fault_disables_strand_and_rejects_subsequent_calls() {
    let rt = Runtime::new().unwrap();
    let fragile_id = rt.weave(&image("fragile.xs")).unwrap();
    assert_eq!(rt.state(fragile_id), Some(State::Active));

    let poke_tool = rt.catalog().get("fragile.poke").unwrap().clone();
    // fragile.poke(0) 触发访问违例故障
    let err = rt.try_call_tool("fragile.poke", 0);
    assert!(matches!(err, Err(CallError::Fault(_))), "应捕获故障: {:?}", err);
    assert_eq!(rt.state(fragile_id), Some(State::Failed));

    // 故障后同一队列的旧句柄与 execute 均不可用
    assert!(rt.call(&poke_tool, 0).is_err());
    assert_eq!(
        rt.execute(fragile_id, |_| -> Result<(), ()> { Ok(()) }).err(),
        Some(QueueError::Unavailable)
    );

    rt.unweave_all();
}

// --- R2 A3: 嵌套 trial + 宿主调用失败 + 正常拆出 + 重激活不重复撤销 ---

#[test]
fn r2_a3_execute_nested_trial_rollback_unweave_and_reactivate_no_double_undo() {
    let rt = Runtime::new().unwrap();
    let counter_id = rt.weave(&image("counter_v1.xs")).unwrap();
    let bumper_id = rt.weave(&image("bumper.xs")).unwrap();
    assert_eq!(rt.state(bumper_id), Some(State::Active));

    let log = Arc::new(Mutex::new(Vec::<&'static str>::new()));
    let undo_count = Arc::new(AtomicUsize::new(0));

    // 1. 一次失败的 execute：其内部所有效应在返回前全部撤回，不留在账本里
    let l1 = Arc::clone(&log);
    let res = rt.execute(bumper_id, move |fx| -> Result<(), &'static str> {
        let la = Arc::clone(&l1);
        fx.record(move || la.lock().unwrap().push("exec_fail_1"));
        let lb = Arc::clone(&l1);
        fx.record(move || lb.lock().unwrap().push("exec_fail_2"));
        Err("abort_exec")
    });
    assert_eq!(res, Ok(Err("abort_exec")));
    assert_eq!(*log.lock().unwrap(), vec!["exec_fail_2", "exec_fail_1"]);
    log.lock().unwrap().clear();

    // 2. 一次成功的 execute，内含成功的嵌套 trial 和失败的嵌套 trial
    let l2 = Arc::clone(&log);
    let cnt = Arc::clone(&undo_count);
    let ok_res = rt.execute(bumper_id, move |fx| -> Result<i32, ()> {
        let la = Arc::clone(&l2);
        let c1 = Arc::clone(&cnt);
        fx.record(move || {
            c1.fetch_add(1, Ordering::SeqCst);
            la.lock().unwrap().push("outer_1");
        });

        // 子块成功 -> 并入父块
        let _: Result<(), ()> = fx.trial(|child| {
            let lb = Arc::clone(&l2);
            let c2 = Arc::clone(&cnt);
            child.record(move || {
                c2.fetch_add(1, Ordering::SeqCst);
                lb.lock().unwrap().push("trial_ok");
            });
            Ok(())
        });

        // 子块失败 -> 立刻撤回，外层保留
        let sub_err: Result<(), &str> = fx.trial(|child| {
            let lc = Arc::clone(&l2);
            child.record(move || lc.lock().unwrap().push("trial_fail_a"));
            let ld = Arc::clone(&l2);
            child.record(move || ld.lock().unwrap().push("trial_fail_b"));
            Err("inner_err")
        });
        assert_eq!(sub_err, Err("inner_err"));
        Ok(99)
    });
    assert_eq!(ok_res, Ok(Ok(99)));
    assert_eq!(*log.lock().unwrap(), vec!["trial_fail_b", "trial_fail_a"]);
    assert_eq!(undo_count.load(Ordering::SeqCst), 0);
    log.lock().unwrap().clear();

    // 3. 撤走依赖 counter -> bumper 自动停用并按逆序撤回 outer_1 和 trial_ok
    rt.unweave(counter_id);
    assert_eq!(rt.state(bumper_id), Some(State::Inactive));
    assert_eq!(*log.lock().unwrap(), vec!["trial_ok", "outer_1"]);
    assert_eq!(undo_count.load(Ordering::SeqCst), 2);
    log.lock().unwrap().clear();

    // 4. 重新织入 counter -> bumper 自动重新激活，再拆出时不得重复撤销上一代的效应
    let _counter2 = rt.weave(&image("counter_v1.xs")).unwrap();
    assert_eq!(rt.state(bumper_id), Some(State::Active));
    rt.unweave_all();
    assert!(log.lock().unwrap().is_empty(), "重激活后拆出不得重复撤销旧代效应");
    assert_eq!(undo_count.load(Ordering::SeqCst), 2);

    // 确认事件里出现过 Deactivated
    let events = rt.events();
    assert!(events.iter().any(|e| matches!(e, Event::Deactivated { name, .. } if name == "bumper")));
}
