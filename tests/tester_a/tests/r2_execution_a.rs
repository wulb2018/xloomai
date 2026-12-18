//! R2 A1–A3 跨平台执行原语测试（x_execution: CallQueue 与 Effects::trial）。

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Barrier, Mutex};
use std::thread;
use std::time::Duration;
use x_execution::{CallQueue, Effects, QueueError};

// --- R2 A1: CallQueue 未发布前拒绝、不阻塞首个请求、FIFO、等待期间持有执行权 ---

#[test]
fn r2_a1_queue_rejects_before_publish_and_does_not_block_first_call() {
    let q = CallQueue::default();
    assert!(!q.is_open());
    // 提前调用多次都应立即返回 Unavailable，且不得占号阻塞发布后的首个调用
    for _ in 0..5 {
        assert_eq!(q.enter().err(), Some(QueueError::Unavailable));
    }

    q.publish();
    assert!(q.is_open());
    let turn = q.enter().expect("发布后的首个调用应立即获得执行权");
    drop(turn);
}

#[test]
fn r2_a1_queue_fifo_ordering_and_holds_turn_while_waiting() {
    let q = Arc::new(CallQueue::default());
    q.publish();

    let order = Arc::new(Mutex::new(Vec::<usize>::new()));
    let active = Arc::new(AtomicUsize::new(0));
    let max_concurrent = Arc::new(AtomicUsize::new(0));

    // 先由主线程持有 Turn 0，期间依次让 1、2、3 排队
    let hold = q.enter().unwrap();
    let mut handles = Vec::new();
    for id in 1..=3 {
        let q2 = Arc::clone(&q);
        let order2 = Arc::clone(&order);
        let active2 = Arc::clone(&active);
        let max2 = Arc::clone(&max_concurrent);
        let started = Arc::new(Barrier::new(2));
        let started2 = Arc::clone(&started);
        handles.push(thread::spawn(move || {
            started2.wait();
            let _turn = q2.enter().unwrap();
            let cur = active2.fetch_add(1, Ordering::SeqCst) + 1;
            max2.fetch_max(cur, Ordering::SeqCst);
            order2.lock().unwrap().push(id);
            // 等待期间保持执行权
            thread::sleep(Duration::from_millis(15));
            active2.fetch_sub(1, Ordering::SeqCst);
        }));
        started.wait();
        // 给刚启动的线程时间进入 enter() 取号，保证按 1 -> 2 -> 3 排队
        thread::sleep(Duration::from_millis(20));
    }

    drop(hold);
    for h in handles {
        h.join().unwrap();
    }

    assert_eq!(max_concurrent.load(Ordering::SeqCst), 1, "同一队列不得并发进入");
    assert_eq!(*order.lock().unwrap(), vec![1, 2, 3], "必须严格按 FIFO 顺序执行");
}

// --- R2 A2: close / wait_idle / poison / 不可重开 ---

#[test]
fn r2_a2_close_wakes_and_rejects_queued_and_wait_idle_waits_inflight() {
    let q = Arc::new(CallQueue::default());
    q.publish();

    let inflight_done = Arc::new(AtomicBool::new(false));
    let turn0 = q.enter().unwrap();

    // 启动两个排队请求
    let mut waiters = Vec::new();
    for _ in 0..2 {
        let q2 = Arc::clone(&q);
        waiters.push(thread::spawn(move || q2.enter().err()));
    }
    thread::sleep(Duration::from_millis(30));

    // 关闭队列：排队请求应被唤醒并收到 Unavailable
    q.close();
    assert!(!q.is_open());
    for w in waiters {
        assert_eq!(w.join().unwrap(), Some(QueueError::Unavailable));
    }

    // wait_idle 必须等待在途调用结束
    let q_idle = Arc::clone(&q);
    let done_check = Arc::clone(&inflight_done);
    let waiter = thread::spawn(move || {
        q_idle.wait_idle();
        assert!(
            done_check.load(Ordering::SeqCst),
            "在途调用结束前 wait_idle 不应返回"
        );
    });

    thread::sleep(Duration::from_millis(30));
    inflight_done.store(true, Ordering::SeqCst);
    drop(turn0);
    waiter.join().unwrap();

    // 关闭后调用 publish 不得重开原队列
    q.publish();
    assert!(!q.is_open());
    assert_eq!(q.enter().err(), Some(QueueError::Unavailable));
}

#[test]
fn r2_a2_poison_rejects_queued_and_subsequent_calls() {
    let q = Arc::new(CallQueue::default());
    q.publish();

    let turn0 = q.enter().unwrap();
    let q2 = Arc::clone(&q);
    let waiter = thread::spawn(move || q2.enter().err());
    thread::sleep(Duration::from_millis(30));

    turn0.poison();
    drop(turn0);

    assert_eq!(waiter.join().unwrap(), Some(QueueError::Poisoned));
    assert_eq!(q.enter().err(), Some(QueueError::Poisoned));
}

// --- R2 A3: 嵌套 trial 撤回顺序与次数 ---

#[test]
fn r2_a3_nested_trial_success_merges_and_failure_rolls_back_immediately() {
    let log = Arc::new(Mutex::new(Vec::<&'static str>::new()));

    {
        let mut root = Effects::default();
        let l = Arc::clone(&log);
        root.record(move || l.lock().unwrap().push("root_1"));

        // 成功的子块：效应并入父块，暂不撤回
        let res: Result<i32, &str> = root.trial(|child| {
            let l1 = Arc::clone(&log);
            child.record(move || l1.lock().unwrap().push("ok_child_1"));
            let inner: Result<(), &str> = child.trial(|grand| {
                let l2 = Arc::clone(&log);
                grand.record(move || l2.lock().unwrap().push("ok_grand_1"));
                Ok(())
            });
            assert!(inner.is_ok());
            Ok(42)
        });
        assert_eq!(res, Ok(42));
        assert!(log.lock().unwrap().is_empty(), "成功子块退出时不应提前撤回");

        // 失败的子块：在交还 Err 之前完成自身及成功孙块的逆序撤回，外层不受影响
        let fail_res: Result<(), &str> = root.trial(|child| {
            let l1 = Arc::clone(&log);
            child.record(move || l1.lock().unwrap().push("fail_child_1"));
            let _ = child.trial(|grand| -> Result<(), &str> {
                let l2 = Arc::clone(&log);
                grand.record(move || l2.lock().unwrap().push("fail_grand_ok"));
                Ok(())
            });
            let l3 = Arc::clone(&log);
            child.record(move || l3.lock().unwrap().push("fail_child_2"));
            Err("boom")
        });
        assert_eq!(fail_res, Err("boom"));
        assert_eq!(
            *log.lock().unwrap(),
            vec!["fail_child_2", "fail_grand_ok", "fail_child_1"],
            "失败子块必须在交还错误前按逆序撤回完毕"
        );

        let l = Arc::clone(&log);
        root.record(move || l.lock().unwrap().push("root_2"));
    }

    // root 离开作用域时，按逆序撤回 root_2 -> ok_grand_1 -> ok_child_1 -> root_1
    assert_eq!(
        *log.lock().unwrap(),
        vec![
            "fail_child_2",
            "fail_grand_ok",
            "fail_child_1",
            "root_2",
            "ok_grand_1",
            "ok_child_1",
            "root_1",
        ]
    );
}
