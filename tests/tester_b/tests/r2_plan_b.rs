//! R2 B4–B8 Windows 运行时测试：after quiet、Context::together 动态 limit 与 Branch::fail、Provider::call/call_in 取消、run_until 唤醒与提供方挂起退役。
#![cfg(all(target_os = "windows", target_arch = "x86_64", target_env = "msvc"))]

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Barrier, Mutex};
use std::task::{Poll, Waker};
use std::thread;
use std::time::{Duration, Instant};
use x_runtime::{Event, GroupError, Plan, QueueError, Runtime, State};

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

// --- R2 B4: after quiet 推迟、丢弃、按登记顺序触发一次与逆序补偿 ---

#[test]
fn r2_b4_after_quiet_defers_discards_fires_in_order_and_compensates_in_reverse() {
    let rt = Runtime::new().unwrap();
    let c = rt.weave(&image("counter_v1.xs")).unwrap();
    let g = rt.weave(&image("gate.xs")).unwrap();
    let w = rt.weave(&image("waiter.xs")).unwrap();
    assert_eq!(rt.state(w), Some(State::Loading), "waiter 挂起期间不应触发 after quiet");

    let fired = Arc::new(Mutex::new(Vec::<&'static str>::new()));
    let comp = Arc::new(Mutex::new(Vec::<&'static str>::new()));

    // 在 counter 上登记：
    // 1. 失败 trial 里的 after_quiet（应丢弃）
    // 2. 正常的 after_quiet #1
    let f1 = Arc::clone(&fired);
    let c1 = Arc::clone(&comp);
    let f_drop = Arc::clone(&fired);
    rt.execute_with(c, move |cx| -> Result<(), ()> {
        let _: Result<(), &str> = cx.trial(|sub| {
            let fd = Arc::clone(&f_drop);
            sub.effects.after_quiet(move || {
                fd.lock().unwrap().push("dropped_trial");
                || {}
            });
            Err("abort")
        });
        let f1a = Arc::clone(&f1);
        let c1a = Arc::clone(&c1);
        cx.effects.after_quiet(move || {
            f1a.lock().unwrap().push("fire_c_1");
            move || c1a.lock().unwrap().push("comp_c_1")
        });
        Ok(())
    })
    .unwrap()
    .unwrap();

    // 在 gate 上登记 after_quiet #2
    let f2 = Arc::clone(&fired);
    let c2 = Arc::clone(&comp);
    rt.execute_with(g, move |cx| -> Result<(), ()> {
        let f2a = Arc::clone(&f2);
        let c2a = Arc::clone(&c2);
        cx.effects.after_quiet(move || {
            f2a.lock().unwrap().push("fire_g_2");
            move || c2a.lock().unwrap().push("comp_g_2")
        });
        Ok(())
    })
    .unwrap()
    .unwrap();

    // 在 counter 上登记 after_quiet #3
    let f3 = Arc::clone(&fired);
    let c3 = Arc::clone(&comp);
    rt.execute_with(c, move |cx| -> Result<(), ()> {
        let f3a = Arc::clone(&f3);
        let c3a = Arc::clone(&c3);
        cx.effects.after_quiet(move || {
            f3a.lock().unwrap().push("fire_c_3");
            move || c3a.lock().unwrap().push("comp_c_3")
        });
        Ok(())
    })
    .unwrap()
    .unwrap();

    // waiter 仍在 PENDING：settle 不应触发任何 after quiet
    rt.settle();
    assert!(
        fired.lock().unwrap().is_empty(),
        "存在挂起激活时 after quiet 必须推迟，实际: {:?}",
        *fired.lock().unwrap()
    );

    // 放行 waiter 并推进到安静态 -> 跨线按登记顺序各执行一次
    rt.call_tool("gate.open", 0).unwrap();
    assert!(rt.run_until(Duration::from_secs(2), |r| !r.has_pending()));
    rt.settle();
    assert_eq!(
        *fired.lock().unwrap(),
        vec!["fire_c_1", "fire_g_2", "fire_c_3"],
        "应按登记顺序执行一次，且失败 trial 的动作已被丢弃"
    );

    // 拆出 counter -> 本线补偿按实际生效逆序执行（comp_c_3 先于 comp_c_1）
    rt.unweave(c);
    assert_eq!(*comp.lock().unwrap(), vec!["comp_c_3", "comp_c_1"]);

    rt.unweave_all();
    assert_eq!(
        *comp.lock().unwrap(),
        vec!["comp_c_3", "comp_c_1", "comp_g_2"]
    );
}

// --- R2 B5: Context::together 动态 limit <= 0 与 Branch::fail 断线 ---

#[test]
fn r2_b5_context_together_non_positive_limit_and_branch_fail_fault_strand() {
    // 1. limit = 0 与 limit = -3 不启动分支，故障事件包含实际值，整线断线
    for bad_limit in [0i64, -3i64] {
        let rt = Runtime::new().unwrap();
        let c = rt.weave(&image("counter_v1.xs")).unwrap();
        let started = Arc::new(AtomicUsize::new(0));
        let st = Arc::clone(&started);

        let res = rt.execute_with(c, move |cx| {
            cx.together(3, Some(bad_limit), move |i, _| -> Result<usize, ()> {
                st.fetch_add(1, Ordering::SeqCst);
                Ok(i)
            })
        });
        assert_eq!(started.load(Ordering::SeqCst), 0, "非法 limit 不得启动任何分支");
        if bad_limit == 0 {
            assert!(matches!(res, Ok(Err(GroupError::ZeroLimit))));
        } else {
            assert!(matches!(res, Ok(Err(GroupError::NegativeLimit(n))) if n == bad_limit));
        }
        assert_eq!(rt.state(c), Some(State::Failed));
        let bad_str = bad_limit.to_string();
        assert!(
            rt.events()
                .iter()
                .any(|e| matches!(e, Event::Fault { detail, .. } if detail.contains(&bad_str))),
            "故障事件应包含实际 limit 值 {bad_str}: {:?}",
            rt.events()
        );
        rt.unweave_all();
    }

    // 2. Branch::fail 断线并撤销
    {
        let rt = Runtime::new().unwrap();
        let c = rt.weave(&image("counter_v1.xs")).unwrap();
        let res = rt.execute_with(c, |cx| {
            cx.together(2, None, |i, branch| -> Result<usize, ()> {
                if i == 1 {
                    branch.fail("branch_panic_reason");
                }
                Ok(i)
            })
        });
        assert!(matches!(res, Ok(Err(GroupError::Failed(_)))));
        assert_eq!(rt.state(c), Some(State::Failed));
        assert!(rt.events().iter().any(
            |e| matches!(e, Event::Fault { detail, .. } if detail.contains("branch_panic_reason"))
        ));
        rt.unweave_all();
    }
}

// --- R2 B6: Provider::call_in 与提供方队列共用及排队取消 ---

#[test]
fn r2_b6_provider_call_in_cancels_while_queued_before_holder_releases() {
    let rt = Arc::new(Runtime::new().unwrap());
    let c = rt.weave(&image("counter_v1.xs")).unwrap();
    let b = rt.weave(&image("bumper.xs")).unwrap();
    assert_eq!(rt.state(b), Some(State::Active));

    let holder_entered = Arc::new(Barrier::new(2));
    let release_holder = Arc::new(Barrier::new(2));

    // 线程 1 占住 counter 的队列
    let rt1 = Arc::clone(&rt);
    let he = Arc::clone(&holder_entered);
    let rh = Arc::clone(&release_holder);
    let t_hold = thread::spawn(move || {
        rt1.execute(c, |_| -> Result<(), ()> {
            he.wait();
            rh.wait();
            Ok(())
        })
        .unwrap()
        .unwrap();
    });
    holder_entered.wait();

    // 主线程在 bumper 上用 together：
    // - 0 号分支排队调用 provider("counter").call_in(branch, ...)
    // - 1 号分支等待 25ms 后传播错误取消整组
    // 0 号分支必须在线程 1 放行之前就以 Cancelled 退出！
    let cancelled_seen = Arc::new(AtomicBool::new(false));
    let cs = Arc::clone(&cancelled_seen);
    let t0 = Instant::now();
    let res = rt.execute_with(b, move |cx| {
        let provider = cx.provider("counter").expect("bumper 应可见 counter 提供方");
        cx.together(2, None, move |i, branch| -> Result<(), &'static str> {
            if i == 0 {
                let r = provider.call_in(branch, || 123);
                if matches!(r, Err(QueueError::Cancelled)) {
                    cs.store(true, Ordering::SeqCst);
                }
                Ok(())
            } else {
                thread::sleep(Duration::from_millis(25));
                Err("cancel_now")
            }
        })
    });
    assert!(
        t0.elapsed() < Duration::from_secs(1),
        "排队中的 call_in 应在持有者释放前即被取消退出"
    );
    assert!(matches!(
        res,
        Ok(Err(GroupError::Propagated {
            index: 1,
            error: "cancel_now"
        }))
    ));
    assert!(
        cancelled_seen.load(Ordering::SeqCst),
        "排队分支应收到 QueueError::Cancelled"
    );

    // 放行持有者后，counter 队列后续取号仍可正常运行
    release_holder.wait();
    t_hold.join().unwrap();
    assert_eq!(rt.call_tool("counter.get", 0), Some(1000));

    rt.unweave_all();
}

// --- R2 B7: 其他队列忙碌时登记 after quiet，run_until 及时唤醒 ---

#[test]
fn r2_b7_after_quiet_wakes_run_until_promptly_when_busy_queue_finishes() {
    let rt = Arc::new(Runtime::new().unwrap());
    let c = rt.weave(&image("counter_v1.xs")).unwrap();
    let g = rt.weave(&image("gate.xs")).unwrap();

    let entered = Arc::new(Barrier::new(2));
    let rt1 = Arc::clone(&rt);
    let ent1 = Arc::clone(&entered);
    let t_busy = thread::spawn(move || {
        rt1.execute(c, |_| -> Result<(), ()> {
            ent1.wait();
            thread::sleep(Duration::from_millis(60));
            Ok(())
        })
        .unwrap()
        .unwrap();
    });
    entered.wait();

    // 在 counter 队列忙碌期间，在 gate 上登记 after_quiet
    let fired = Arc::new(AtomicBool::new(false));
    let f1 = Arc::clone(&fired);
    rt.execute_with(g, move |cx| -> Result<(), ()> {
        cx.effects.after_quiet(move || {
            f1.store(true, Ordering::SeqCst);
            || {}
        });
        Ok(())
    })
    .unwrap()
    .unwrap();

    // run_until 应在 counter 队列结束后及时唤醒，不必等到 3 秒超时
    let t0 = Instant::now();
    let ok = rt.run_until(Duration::from_secs(3), |_| fired.load(Ordering::SeqCst));
    let elapsed = t0.elapsed();
    t_busy.join().unwrap();

    assert!(ok, "after quiet 应被触发");
    assert!(
        elapsed < Duration::from_secs(1),
        "run_until 应在忙碌队列结束后及时唤醒，实际耗时 {:?}",
        elapsed
    );
    rt.unweave_all();
}

// --- R2 B8: 提供方在条件块挂起，消费方排队时被退役 -> Cancelled 且拆出不等提供方 ---

#[test]
fn r2_b8_consumer_retired_while_queued_on_provider_pending_in_during_steps() {
    let rt = Arc::new(Runtime::new().unwrap());
    let g = rt.weave(&image("gate.xs")).unwrap();

    // counter_v1 挂一个 during_steps(&["gate"])，进入后挂起，占住 counter 的队列或条件块
    let saved_waker: Arc<Mutex<Option<Waker>>> = Arc::new(Mutex::new(None));
    let resume = Arc::new(AtomicBool::new(false));
    let sw = Arc::clone(&saved_waker);
    let rs = Arc::clone(&resume);
    let c_plan = Plan::default().during_steps(&["gate"], move || {
        let sw = Arc::clone(&sw);
        let rs = Arc::clone(&rs);
        move |_, waker| {
            if rs.load(Ordering::SeqCst) {
                Poll::Ready(Ok(()))
            } else {
                *sw.lock().unwrap() = Some(waker.clone());
                Poll::Pending
            }
        }
    });

    // 先织入 counter（挂起在 gate 条件块），再织入 consumer (bumper)
    // 注意：先不织入 gate，让 counter 和 bumper 都 Active，再织入 gate 让 counter 挂起在 during_steps！
    rt.unweave(g);
    let c = rt.weave_with(&image("counter_v1.xs"), &c_plan).unwrap();
    let b = rt.weave(&image("bumper.xs")).unwrap();
    assert_eq!(rt.state(c), Some(State::Active));
    assert_eq!(rt.state(b), Some(State::Active));

    // 织入 gate -> counter 进入 during_steps 并挂起（持有 counter 的队列）
    let _g2 = rt.weave(&image("gate.xs")).unwrap();
    assert!(saved_waker.lock().unwrap().is_some(), "counter 应在 during_steps 中挂起");

    // 线程 1：消费方 bumper 通过 Provider::call 在 counter 上排队
    let rt1 = Arc::clone(&rt);
    let started = Arc::new(Barrier::new(2));
    let st1 = Arc::clone(&started);
    let t_call = thread::spawn(move || {
        rt1.execute_with(b, move |cx| {
            let p = cx.provider("counter").unwrap();
            st1.wait();
            p.call(|| 42)
        })
    });
    started.wait();
    thread::sleep(Duration::from_millis(30));

    // 主线程退役消费方 bumper：拆出不得等待 counter 的外部唤醒！
    let t0 = Instant::now();
    rt.unweave(b);
    assert!(
        t0.elapsed() < Duration::from_secs(1),
        "退役消费方不应等待提供方的外部事件"
    );

    let call_res = t_call.join().unwrap();
    assert!(
        matches!(call_res, Ok(Err(QueueError::Cancelled))),
        "排队中的消费方被退役时应返回 QueueError::Cancelled，实际: {:?}",
        call_res
    );

    // 恢复提供方后，提供方后续取号仍可正常执行
    resume.store(true, Ordering::SeqCst);
    saved_waker.lock().unwrap().take().unwrap().wake();
    assert!(rt.run_until(Duration::from_secs(2), |r| !r.has_pending()));
    assert_eq!(rt.call_tool("counter.get", 0), Some(0));

    rt.unweave_all();
}
