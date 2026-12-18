//! R2 A5/A7 跨平台单元测试（x_execution: Field 分层写入与漂移、Owner 逐值释放）。

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use x_execution::{Access, Effects, Field, Owner};

#[test]
fn r2_a5_field_layered_middle_remove_top_restore_and_external_drift() {
    // 1. 抽掉中间层后，顶层撤回恢复到初始值
    let f = Field::new("brightness", Access::Layered, vec![10u8, 20u8]);
    let drifted = Arc::new(AtomicBool::new(false));
    let mut fx1 = Effects::default();
    let mut fx2 = Effects::default();

    let d1 = Arc::clone(&drifted);
    f.assign(&mut fx1, &[30, 40], move || d1.store(true, Ordering::SeqCst))
        .unwrap();
    let d2 = Arc::clone(&drifted);
    f.assign(&mut fx2, &[50, 60], move || d2.store(true, Ordering::SeqCst))
        .unwrap();
    assert_eq!(f.read(), vec![50, 60]);

    // 宽度不对被拒绝
    assert!(f.assign(&mut fx2, &[1], || {}).is_err());
    assert!(f.external_write(&[1, 2, 3]).is_err());

    // 抽掉中间层 fx1：值仍为 [50, 60]，未漂移
    drop(fx1);
    assert_eq!(f.read(), vec![50, 60]);
    assert!(!drifted.load(Ordering::SeqCst));

    // 撤回顶层 fx2：应直接恢复到初始值 [10, 20]
    drop(fx2);
    assert_eq!(f.read(), vec![10, 20]);
    assert!(!drifted.load(Ordering::SeqCst));

    // 2. 外部写入导致漂移：撤回时不覆盖外部值，且触发 drift 回调
    let mut fx3 = Effects::default();
    let d3 = Arc::clone(&drifted);
    f.assign(&mut fx3, &[70, 80], move || d3.store(true, Ordering::SeqCst))
        .unwrap();
    f.external_write(&[99, 99]).unwrap();
    drop(fx3);
    assert!(drifted.load(Ordering::SeqCst), "外部改写后撤回应触发漂移通知");
    assert_eq!(f.read(), vec![99, 99], "漂移后不得覆盖外部值");
}

#[test]
fn r2_a7_owner_per_value_wrong_owner_replace_remove_and_block() {
    let live = Arc::new(AtomicUsize::new(0));
    {
        let mut o1 = Owner::new(Arc::clone(&live));
        let mut o2 = Owner::new(Arc::clone(&live));

        let v1 = o1.copy(b"hello");
        assert_eq!(o1.bytes(), 5);
        assert_eq!(live.load(Ordering::Relaxed), 5);
        assert_eq!(o1.get(v1), Some(&b"hello"[..]));

        // 错误主人不能读、改、删
        assert_eq!(o2.get(v1), None);
        assert!(!o2.replace(v1, b"nope"));
        assert!(!o2.remove(v1));

        // 替换（变长与变短）
        assert!(o1.replace(v1, b"hello_world"));
        assert_eq!(o1.bytes(), 11);
        assert_eq!(live.load(Ordering::Relaxed), 11);
        assert!(o1.replace(v1, b"hi"));
        assert_eq!(o1.bytes(), 2);
        assert_eq!(live.load(Ordering::Relaxed), 2);

        // block 临时主人退出时自动释放
        let seen_inside = o1.block(|tmp| {
            let tv = tmp.copy(b"temp_data");
            assert_eq!(tmp.bytes(), 9);
            assert_eq!(live.load(Ordering::Relaxed), 11);
            assert_eq!(tmp.get(tv), Some(&b"temp_data"[..]));
            tv
        });
        assert_eq!(live.load(Ordering::Relaxed), 2);
        assert_eq!(o1.get(seen_inside), None);

        // 删除后旧句柄失效
        assert!(o1.remove(v1));
        assert!(!o1.remove(v1));
        assert_eq!(o1.get(v1), None);
        assert_eq!(o1.bytes(), 0);
        assert_eq!(live.load(Ordering::Relaxed), 0);

        let _v2 = o2.copy(b"remain");
        assert_eq!(live.load(Ordering::Relaxed), 6);
    }
    // 容器销毁后归零
    assert_eq!(live.load(Ordering::Relaxed), 0);
}
