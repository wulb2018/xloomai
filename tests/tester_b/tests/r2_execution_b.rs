//! R2 B1–B3 跨平台执行原语测试（x_execution: Effects::together、错误传播与撤销、Budget）。

use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use x_execution::{Budget, Effects, GroupError, OverBudget};

// --- R2 B1: together 顺序、空/单/多、limit 边界与在途上限 ---

#[test]
fn r2_b1_together_reverse_completion_preserves_index_order() {
    let mut fx = Effects::default();
    let res: Vec<usize> = fx
        .together(5, None, |i, _| -> Result<usize, ()> {
            // 越靠前的下标睡得越久，强制反序完成
            thread::sleep(Duration::from_millis(((5 - i) as u64) * 10));
            Ok(i * 10)
        })
        .unwrap();
    assert_eq!(res, vec![0, 10, 20, 30, 40]);
}

#[test]
fn r2_b1_together_empty_single_and_limit_variants() {
    let mut fx = Effects::default();

    // 空列表
    let empty: Vec<usize> = fx.together(0, None, |i, _| -> Result<usize, ()> { Ok(i) }).unwrap();
    assert!(empty.is_empty());

    // 单项
    let one: Vec<usize> = fx.together(1, Some(1), |i, _| -> Result<usize, ()> { Ok(i + 7) }).unwrap();
    assert_eq!(one, vec![7]);

    // limit = 0 被拒绝
    let zero_err = fx.together(3, Some(0), |i, _| -> Result<usize, ()> { Ok(i) });
    assert!(matches!(zero_err, Err(GroupError::ZeroLimit)));

    // limit = 1、等于项数、超过项数
    for limit in [Some(1), Some(4), Some(10), None] {
        let active = AtomicUsize::new(0);
        let max_active = AtomicUsize::new(0);
        let vals: Vec<usize> = fx
            .together(4, limit, |i, _| -> Result<usize, ()> {
                let cur = active.fetch_add(1, Ordering::SeqCst) + 1;
                max_active.fetch_max(cur, Ordering::SeqCst);
                thread::sleep(Duration::from_millis(10));
                active.fetch_sub(1, Ordering::SeqCst);
                Ok(i)
            })
            .unwrap();
        assert_eq!(vals, vec![0, 1, 2, 3]);
        if let Some(cap) = limit {
            assert!(
                max_active.load(Ordering::SeqCst) <= cap,
                "在途并发 {} 超过了 limit {}",
                max_active.load(Ordering::SeqCst),
                cap
            );
        }
    }
}

// --- R2 B2: 普通错误值 vs 传播错误、取消、等待退出后逆序撤销、父块不动 ---

#[test]
fn r2_b2_normal_error_value_does_not_cancel_group() {
    let mut fx = Effects::default();
    let results: Vec<Result<usize, &'static str>> = fx
        .together(3, None, |i, _| -> Result<Result<usize, &'static str>, ()> {
            if i == 1 {
                Ok(Err("soft_err"))
            } else {
                Ok(Ok(i))
            }
        })
        .unwrap();
    assert_eq!(results, vec![Ok(0), Err("soft_err"), Ok(2)]);
}

#[test]
fn r2_b2_propagated_error_cancels_wakes_waits_and_rolls_back_in_reverse_leaving_parent_intact() {
    let undo_log = Arc::new(Mutex::new(Vec::<String>::new()));
    let parent_undone = Arc::new(AtomicBool::new(false));
    let inflight_exited = Arc::new(AtomicBool::new(false));
    let undo_saw_inflight_exited = Arc::new(AtomicBool::new(true));
    let started = Arc::new(AtomicUsize::new(0));

    {
        let mut parent = Effects::default();
        let pu = Arc::clone(&parent_undone);
        parent.record(move || pu.store(true, Ordering::SeqCst));

        // limit = 3，共 8 项：
        // - 0 号项：立刻生效登记 effect_0 并成功完成
        // - 1 号项：先登记 effect_1，再 wait(2s)，被取消后延迟 25ms 退出
        // - 2 号项：等 15ms 后传播 Err("fatal")
        // - 3..8 号项：不应再被领取
        let log_ref = &undo_log;
        let inflight_ref = &inflight_exited;
        let saw_ref = &undo_saw_inflight_exited;
        let started_ref = &started;

        let t0 = Instant::now();
        let res: Result<Vec<usize>, GroupError<&'static str>> =
            parent.together(8, Some(3), |i, branch| {
                started_ref.fetch_add(1, Ordering::SeqCst);
                match i {
                    0 => {
                        let l = Arc::clone(log_ref);
                        let inf = Arc::clone(inflight_ref);
                        let saw = Arc::clone(saw_ref);
                        branch.effect(|| {
                            ((), move || {
                                if !inf.load(Ordering::SeqCst) {
                                    saw.store(false, Ordering::SeqCst);
                                }
                                l.lock().unwrap().push("undo_0".into());
                            })
                        });
                        Ok(0)
                    }
                    1 => {
                        thread::sleep(Duration::from_millis(5));
                        let l = Arc::clone(log_ref);
                        let inf = Arc::clone(inflight_ref);
                        let saw = Arc::clone(saw_ref);
                        branch.effect(|| {
                            ((), move || {
                                if !inf.load(Ordering::SeqCst) {
                                    saw.store(false, Ordering::SeqCst);
                                }
                                l.lock().unwrap().push("undo_1".into());
                            })
                        });
                        let completed = branch.wait(Duration::from_secs(2));
                        assert!(!completed, "等待中的分支应被取消唤醒");
                        thread::sleep(Duration::from_millis(25));
                        inflight_ref.store(true, Ordering::SeqCst);
                        Ok(1)
                    }
                    2 => {
                        thread::sleep(Duration::from_millis(20));
                        Err("fatal")
                    }
                    _ => {
                        // 如果在 0 号项完成、2 号项尚未失败之间短暂被领取了第 3 项，等待取消即可
                        branch.wait(Duration::from_secs(2));
                        Ok(i)
                    }
                }
            });

        assert!(
            t0.elapsed() < Duration::from_secs(1),
            "取消应及时唤醒等待项，不应等到 2s 超时"
        );
        assert!(matches!(
            res,
            Err(GroupError::Propagated {
                index: 2,
                error: "fatal"
            })
        ));
        assert!(
            started.load(Ordering::SeqCst) < 8,
            "传播错误后未领取项应停止，实际启动了 {} 项",
            started.load(Ordering::SeqCst)
        );
        assert!(
            undo_saw_inflight_exited.load(Ordering::SeqCst),
            "在途操作退出后才能执行逆操作"
        );
        assert_eq!(
            *undo_log.lock().unwrap(),
            vec!["undo_1".to_string(), "undo_0".to_string()],
            "应按实际生效顺序的逆序撤回，包括已完成的项"
        );
        assert!(
            !parent_undone.load(Ordering::SeqCst),
            "父块原有效应不应被撤回"
        );
    }

    // 离开作用域后父块才撤回
    assert!(parent_undone.load(Ordering::SeqCst));
}

// --- R2 B3: Budget token 与时间 ---

#[test]
fn r2_b3_budget_tokens_exact_and_no_deduct_on_overcharge() {
    let b = Budget::new(Some(100), None);
    assert_eq!(b.remaining_tokens(), Some(100));
    assert_eq!(b.remaining_time(), Ok(None));

    // 超额不扣减
    assert_eq!(b.charge(101), Err(OverBudget::Tokens));
    assert_eq!(b.remaining_tokens(), Some(100));

    // 恰好耗尽
    assert_eq!(b.charge(40), Ok(()));
    assert_eq!(b.charge(60), Ok(()));
    assert_eq!(b.remaining_tokens(), Some(0));

    // 耗尽后再扣 1 失败，扣 0 允许
    assert_eq!(b.charge(1), Err(OverBudget::Tokens));
    assert_eq!(b.charge(0), Ok(()));
}

#[test]
fn r2_b3_budget_concurrent_charge_no_overdraft() {
    let b = Arc::new(Budget::new(Some(1000), Some(Duration::from_secs(10))));
    let charged = Arc::new(AtomicU64::new(0));

    thread::scope(|s| {
        for _ in 0..8 {
            let b = Arc::clone(&b);
            let charged = Arc::clone(&charged);
            s.spawn(move || {
                for _ in 0..200 {
                    if b.charge(3).is_ok() {
                        charged.fetch_add(3, Ordering::SeqCst);
                    }
                }
            });
        }
    });

    let total = charged.load(Ordering::SeqCst);
    let left = b.remaining_tokens().unwrap();
    assert_eq!(total + left, 1000, "并发扣减总和 + 余额必须守恒");
    assert!(total <= 1000 && left < 3, "不得透支且应扣至余额不足 3");
}

#[test]
fn r2_b3_budget_zero_timeout_and_expiry() {
    // 零时限立刻超时
    let zero = Budget::new(Some(100), Some(Duration::ZERO));
    assert_eq!(zero.remaining_time(), Err(OverBudget::Time));
    assert_eq!(zero.charge(1), Err(OverBudget::Time));
    assert_eq!(zero.remaining_tokens(), Some(100), "超时后不得扣减 token");

    // 到期后拒绝扣费
    let short = Budget::new(Some(100), Some(Duration::from_millis(30)));
    assert_eq!(short.charge(10), Ok(()));
    thread::sleep(Duration::from_millis(50));
    assert_eq!(short.remaining_time(), Err(OverBudget::Time));
    assert_eq!(short.charge(10), Err(OverBudget::Time));
    assert_eq!(short.remaining_tokens(), Some(90));
}
