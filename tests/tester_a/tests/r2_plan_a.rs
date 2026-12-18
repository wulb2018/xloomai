//! R2 A4–A9 Windows 运行时测试：Plan 占用预检、Context::write 与漂移、嵌套 during、Owner、during_steps 与事务挂起。
#![cfg(all(target_os = "windows", target_arch = "x86_64", target_env = "msvc"))]

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Poll, Waker};
use std::thread;
use std::time::Duration;
use x_runtime::{Access, Change, Event, Field, Plan, Runtime, State};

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

// --- R2 A4: Plan 占用预检（X0820 独占字段、X0821 非交换 act、批内冲突不退役旧版本） ---

#[test]
fn r2_a4_plan_exclusive_field_x0820_and_non_commuting_act_x0821() {
    let rt = Runtime::new().unwrap();
    let c = rt.weave(&image("counter_v1.xs")).unwrap();
    assert_eq!(rt.state(c), Some(State::Active));

    let f_excl = Field::new("gain", Access::Exclusive, vec![0u8, 0u8]);
    let p1 = Plan::default()
        .write(f_excl.clone())
        .act("counter", "reset", false);
    let b1 = rt.weave_with(&image("bumper.xs"), &p1).unwrap();
    assert_eq!(rt.state(b1), Some(State::Active));

    // 1. 独占字段冲突报 X0820
    let p_field_conflict = Plan::default().write(f_excl.clone());
    let err_field = rt
        .weave_with(&image("stepper.xs"), &p_field_conflict)
        .unwrap_err();
    assert!(
        err_field.contains("X0820"),
        "独占字段冲突应报 X0820，实际: {err_field}"
    );

    // 2. 非交换 act 冲突报 X0821
    let p_act_conflict = Plan::default().act("counter", "reset", false);
    let err_act = rt
        .weave_with(&image("stepper.xs"), &p_act_conflict)
        .unwrap_err();
    assert!(
        err_act.contains("X0821"),
        "非交换 act 冲突应报 X0821，实际: {err_act}"
    );

    // 3. 同一批次内互相冲突：预检失败且不得退役旧版本 b1
    let f_batch = Field::new("batch_f", Access::Exclusive, vec![1u8]);
    let pb1 = Plan::default().write(f_batch.clone());
    let pb2 = Plan::default().write(f_batch.clone());
    let stepper_path = image("stepper.xs");
    let txn_err = rt
        .transaction(&[
            Change::ReplaceWith(b1, &stepper_path, &pb1),
            Change::InsertWith(&stepper_path, &pb2),
        ])
        .unwrap_err();
    assert!(
        txn_err.contains("X0820"),
        "批内独占冲突应报 X0820，实际: {txn_err}"
    );
    assert_eq!(rt.state(b1), Some(State::Active), "预检失败不能退役旧版本");

    // 4. commutes: true 的 act 允许多个消费方共存
    let pc1 = Plan::default().act("counter", "bump", true);
    let pc2 = Plan::default().act("counter", "bump", true);
    let s1 = rt.weave_with(&image("stepper.xs"), &pc1).unwrap();
    let s2 = rt.weave_with(&image("stepper.xs"), &pc2).unwrap();
    assert_eq!(rt.state(s1), Some(State::Active));
    assert_eq!(rt.state(s2), Some(State::Active));

    rt.unweave_all();
}

// --- R2 A5: Context::write 限制、漂移事件、trial 回滚、换线回滚恢复旧 Plan ---

#[test]
fn r2_a5_context_write_restrictions_drift_event_and_reweave_rollback() {
    let rt = Runtime::new().unwrap();
    let c = rt.weave(&image("counter_v1.xs")).unwrap();
    let field = Field::new("level", Access::Layered, vec![1u8]);

    let p1 = Plan::default().write(field.clone()).on_weave(|cx| {
        // 未声明的字段与错误宽度失败
        assert!(cx.write("unknown", &[2]).is_err());
        assert!(cx.write("level", &[2, 3]).is_err());
        // trial 失败会回滚写入
        let _: Result<(), &str> = cx.trial(|sub| {
            sub.write("level", &[99]).unwrap();
            Err("revert")
        });
        cx.write("level", &[10])
    });

    let b1 = rt.weave_with(&image("bumper.xs"), &p1).unwrap();
    assert_eq!(rt.state(b1), Some(State::Active));
    assert_eq!(field.read(), vec![10]);

    // execute_with 内不允许 Context::write
    let exec_write = rt
        .execute_with(b1, |cx| cx.write("level", &[20]))
        .unwrap();
    assert!(exec_write.is_err(), "execute_with 内不应允许 <~ 写入");

    // 换线失败回滚后，旧 Plan 应重新生效并写回 [10]
    let bad_path = image("bumper_v3_bad.xs");
    let _ = rt.transaction(&[Change::Replace(b1, &bad_path)]);
    assert_eq!(field.read(), vec![10], "换线回滚后旧 Plan 应重新生效");

    // 外部写入造成漂移 -> 拆出时产生 Event::Drift 且不覆盖外部值
    rt.clear_events();
    field.external_write(&[77]).unwrap();
    rt.unweave(c);
    assert_eq!(field.read(), vec![77]);
    assert!(
        rt.events()
            .iter()
            .any(|e| matches!(e, Event::Drift { field: name, .. } if name == "level")),
        "外部漂移应发出 Event::Drift: {:?}",
        rt.events()
    );

    rt.unweave_all();
}

// --- R2 A6: 嵌套 during 顺序、主织入体不重跑、可选端口可见性 ---

#[test]
fn r2_a6_nested_during_order_no_main_rerun_and_optional_port_visibility() {
    let rt = Runtime::new().unwrap();
    let log = Arc::new(Mutex::new(Vec::<&'static str>::new()));
    let main_runs = Arc::new(AtomicUsize::new(0));

    let l_main = Arc::clone(&log);
    let m_runs = Arc::clone(&main_runs);
    let l_d1 = Arc::clone(&log);
    let l_d2 = Arc::clone(&log);

    // deep.xs 无自带依赖/提供，适合挂载两层嵌套 during（counter -> gate）
    let plan = Plan::default()
        .on_weave(move |cx| {
            m_runs.fetch_add(1, Ordering::SeqCst);
            assert!(cx.provider("counter").is_none());
            assert!(cx.provider("gate").is_none());
            l_main.lock().unwrap().push("main_enter");
            let l_u = Arc::clone(&l_main);
            cx.effects.record(move || l_u.lock().unwrap().push("main_undo"));
            Ok(())
        })
        .during(&["counter"], move |cx| {
            assert!(cx.provider("counter").is_some());
            assert!(cx.provider("gate").is_none());
            l_d1.lock().unwrap().push("outer_enter");
            let l_u = Arc::clone(&l_d1);
            cx.effects.record(move || l_u.lock().unwrap().push("outer_undo"));
            Ok(())
        })
        .during(&["counter", "gate"], move |cx| {
            assert!(cx.provider("counter").is_some());
            assert!(cx.provider("gate").is_some());
            l_d2.lock().unwrap().push("inner_enter");
            let l_u = Arc::clone(&l_d2);
            cx.effects.record(move || l_u.lock().unwrap().push("inner_undo"));
            Ok(())
        });

    let d = rt.weave_with(&image("deep.xs"), &plan).unwrap();
    assert_eq!(rt.state(d), Some(State::Active));
    assert_eq!(main_runs.load(Ordering::SeqCst), 1);
    assert_eq!(*log.lock().unwrap(), vec!["main_enter"]);

    // 先加入 gate（外层 counter 尚未到）-> 内层不进入
    let gate = rt.weave(&image("gate.xs")).unwrap();
    assert_eq!(*log.lock().unwrap(), vec!["main_enter"]);

    // 加入 counter -> 外层先进入，内层随后进入，主织入体不重跑
    let c = rt.weave(&image("counter_v1.xs")).unwrap();
    assert_eq!(main_runs.load(Ordering::SeqCst), 1);
    assert_eq!(
        *log.lock().unwrap(),
        vec!["main_enter", "outer_enter", "inner_enter"]
    );

    // 撤走 counter -> 内层先撤回，外层后撤回，主织入体不动
    rt.unweave(c);
    assert_eq!(rt.state(d), Some(State::Active));
    assert_eq!(rt.state(gate), Some(State::Active));
    assert_eq!(main_runs.load(Ordering::SeqCst), 1);
    assert_eq!(
        *log.lock().unwrap(),
        vec![
            "main_enter",
            "outer_enter",
            "inner_enter",
            "inner_undo",
            "outer_undo",
        ]
    );

    // 拆出 deep -> 撤回主织入体
    rt.unweave_all();
    assert_eq!(
        *log.lock().unwrap(),
        vec![
            "main_enter",
            "outer_enter",
            "inner_enter",
            "inner_undo",
            "outer_undo",
            "main_undo",
        ]
    );
}

// --- R2 A7: execute_with 中的 memory 与 temporary 生命周期及 live_region_bytes ---

#[test]
fn r2_a7_runtime_execute_with_memory_temporary_and_live_region_bytes() {
    let rt = Runtime::new().unwrap();
    let c = rt.weave(&image("counter_v1.xs")).unwrap();
    let base_bytes = rt.live_region_bytes();

    // 成功调用：temporary 释放，memory 保留
    rt.execute_with(c, |cx| -> Result<(), ()> {
        let _tmp = cx.temporary.copy(&[1u8; 64]);
        let _mem = cx.memory.copy(&[2u8; 128]);
        assert!(cx.temporary.bytes() == 64 && cx.memory.bytes() == 128);
        Ok(())
    })
    .unwrap()
    .unwrap();
    assert_eq!(rt.live_region_bytes(), base_bytes + 128);

    // 失败调用：temporary 同样释放
    let _: Result<Result<(), &str>, _> = rt.execute_with(c, |cx| {
        let _tmp = cx.temporary.copy(&[3u8; 256]);
        Err("fail")
    });
    assert_eq!(rt.live_region_bytes(), base_bytes + 128);

    // 整体拆出后归零
    rt.unweave_all();
    assert_eq!(rt.live_region_bytes(), 0);
}

// --- R2 A8: Plan::during_steps 跨线程唤醒、重建帧与等待中撤回 ---

#[test]
fn r2_a8_during_steps_cross_thread_wakeup_frame_rebuild_and_unweave_rollback() {
    let rt = Arc::new(Runtime::new().unwrap());
    let field = Field::new("step_f", Access::Layered, vec![0u8]);
    let saved_waker: Arc<Mutex<Option<Waker>>> = Arc::new(Mutex::new(None));
    let frame_builds = Arc::new(AtomicUsize::new(0));
    let main_runs = Arc::new(AtomicUsize::new(0));

    let sw = Arc::clone(&saved_waker);
    let fb = Arc::clone(&frame_builds);
    let mr = Arc::clone(&main_runs);
    let plan = Plan::default()
        .write(field.clone())
        .on_weave(move |_| {
            mr.fetch_add(1, Ordering::SeqCst);
            Ok(())
        })
        .during_steps(&["counter"], move || {
            fb.fetch_add(1, Ordering::SeqCst);
            let sw = Arc::clone(&sw);
            let mut step = 0usize;
            move |cx, waker| {
                match step {
                    0 => {
                        cx.write("step_f", &[1]).unwrap();
                        step = 1;
                        // 先唤醒再挂起：下一轮立即继续
                        waker.wake_by_ref();
                        Poll::Pending
                    }
                    1 => {
                        cx.write("step_f", &[2]).unwrap();
                        step = 2;
                        *sw.lock().unwrap() = Some(waker.clone());
                        Poll::Pending
                    }
                    _ => {
                        cx.write("step_f", &[3]).unwrap();
                        Poll::Ready(Ok(()))
                    }
                }
            }
        });

    let g = rt.weave_with(&image("deep.xs"), &plan).unwrap();
    let c1 = rt.weave(&image("counter_v1.xs")).unwrap();
    assert_eq!(field.read(), vec![2], "前两步应已写入且停在第 2 步挂起");
    assert_eq!(frame_builds.load(Ordering::SeqCst), 1);

    // 跨线程唤醒完成第 3 步
    let old_waker = saved_waker.lock().unwrap().take().unwrap();
    let w_clone = old_waker.clone();
    let t = thread::spawn(move || {
        thread::sleep(Duration::from_millis(20));
        w_clone.wake();
    });
    assert!(rt.run_until(Duration::from_secs(2), |_| field.read() == vec![3]));
    t.join().unwrap();

    // 旧步骤的 Waker 重复唤醒无害
    old_waker.wake();
    rt.settle();
    assert_eq!(field.read(), vec![3]);
    assert_eq!(main_runs.load(Ordering::SeqCst), 1, "主织入体不得重跑");

    // 撤走 counter 后重新加入：重建帧并在挂起时直接拆出 counter，写入应全部回滚到 [0]
    rt.unweave(c1);
    assert_eq!(field.read(), vec![0]);

    let c2 = rt.weave(&image("counter_v1.xs")).unwrap();
    assert_eq!(frame_builds.load(Ordering::SeqCst), 2, "每次进入必须重建帧");
    assert_eq!(field.read(), vec![2]);
    rt.unweave(c2);
    assert_eq!(field.read(), vec![0], "等待中撤走外层提供方应按逆序撤回各步写入");
    assert_eq!(rt.state(g), Some(State::Active));

    rt.unweave_all();
}

// --- R2 A9: 事务中新成员条件块挂起时不提交，成功才提交，失败还原旧版本 ---

#[test]
fn r2_a9_transaction_with_pending_during_steps_commits_on_success_and_rolls_back_on_fail() {
    // 1. 挂起期间不提交，独立线可继续，唤醒成功后提交
    {
        let rt = Runtime::new().unwrap();
        let _c = rt.weave(&image("counter_v1.xs")).unwrap();
        let g1 = rt.weave(&image("deep.xs")).unwrap();
        let canvas_id = rt.weave(&image("canvas.xs")).unwrap();
        assert_eq!(rt.state(canvas_id), Some(State::Active));

        let saved_waker: Arc<Mutex<Option<Waker>>> = Arc::new(Mutex::new(None));
        let ready = Arc::new(AtomicBool::new(false));
        let sw = Arc::clone(&saved_waker);
        let rd = Arc::clone(&ready);
        let plan = Plan::default().during_steps(&["counter"], move || {
            let sw = Arc::clone(&sw);
            let rd = Arc::clone(&rd);
            move |_, waker| {
                if rd.load(Ordering::SeqCst) {
                    Poll::Ready(Ok(()))
                } else {
                    *sw.lock().unwrap() = Some(waker.clone());
                    Poll::Pending
                }
            }
        });

        rt.clear_events();
        let gauge_path = image("deep.xs");
        let _ = rt
            .transaction(&[Change::ReplaceWith(g1, &gauge_path, &plan)])
            .unwrap();
        assert!(
            !rt.events()
                .iter()
                .any(|e| matches!(e, Event::Committed { .. })),
            "条件块挂起时事务不得提前提交"
        );
        // 独立线 canvas 仍可运行
        assert!(rt.call_tool("canvas.pixel", 0).is_some());

        // 唤醒完成
        ready.store(true, Ordering::SeqCst);
        saved_waker.lock().unwrap().take().unwrap().wake();
        assert!(rt.run_until(Duration::from_secs(2), |r| {
            r.events()
                .iter()
                .any(|e| matches!(e, Event::Committed { .. }))
        }));
        rt.unweave_all();
    }

    // 2. 挂起后最后一步失败 -> 回滚并还原旧版本
    {
        let rt = Runtime::new().unwrap();
        let _c = rt.weave(&image("counter_v1.xs")).unwrap();
        let f = Field::new("old_val", Access::Layered, vec![0u8]);
        let old_plan = Plan::default()
            .write(f.clone())
            .on_weave(|cx| cx.write("old_val", &[42]));
        let g1 = rt.weave_with(&image("deep.xs"), &old_plan).unwrap();
        assert_eq!(f.read(), vec![42]);

        let saved_waker: Arc<Mutex<Option<Waker>>> = Arc::new(Mutex::new(None));
        let fail_now = Arc::new(AtomicBool::new(false));
        let sw = Arc::clone(&saved_waker);
        let fl = Arc::clone(&fail_now);
        let new_plan = Plan::default().during_steps(&["counter"], move || {
            let sw = Arc::clone(&sw);
            let fl = Arc::clone(&fl);
            move |_, waker| {
                if fl.load(Ordering::SeqCst) {
                    Poll::Ready(Err("step failed".into()))
                } else {
                    *sw.lock().unwrap() = Some(waker.clone());
                    Poll::Pending
                }
            }
        });

        rt.clear_events();
        let gauge_path = image("deep.xs");
        let _ = rt
            .transaction(&[Change::ReplaceWith(g1, &gauge_path, &new_plan)])
            .unwrap();

        fail_now.store(true, Ordering::SeqCst);
        saved_waker.lock().unwrap().take().unwrap().wake();
        assert!(rt.run_until(Duration::from_secs(2), |r| {
            r.events()
                .iter()
                .any(|e| matches!(e, Event::RolledBack { .. }))
        }));
        assert_eq!(f.read(), vec![42], "事务失败回滚后旧版本 Plan 应还原");
        rt.unweave_all();
    }
}
