//! M6 MB1 & MB10 跨平台测试（Windows 与 Linux/WSL）：x_membrane::Segment 创建、校验、边界与生命周期。

use x_membrane::{Segment, canonical_name};

fn unique_name(tag: &str) -> String {
    format!("x_mb_{tag}_{}", std::process::id())
}

#[test]
fn m6_mb1_segment_create_open_bounds_and_errors() {
    let name = unique_name("mb1");
    let local_name = format!("Local\\{name}");

    // 1. 合法名称规范化与非法名称拒绝
    assert_eq!(canonical_name(&name).unwrap(), local_name);
    assert_eq!(canonical_name(&local_name).unwrap(), local_name);
    for bad in [
        "",
        "Local\\",
        "a/b",
        "a\\b",
        "bad\0name",
        "xloom.meta.foo",
        "xloom.lock.bar",
        "Local\\xloom.meta.foo",
        "Local\\xloom.lock.bar",
    ] {
        assert!(Segment::create(bad, 16).is_err(), "非法名应失败: {bad:?}");
        assert!(Segment::open(bad, false).is_err(), "打开非法名应失败: {bad:?}");
    }
    let too_long = "a".repeat(201);
    assert!(Segment::create(&too_long, 16).is_err(), "超过 200 字节应失败");

    // 2. 零容量与打开不存在的名字失败
    assert!(Segment::create(&name, 0).is_err(), "零容量应失败");
    assert!(Segment::open(&name, false).is_err(), "打开不存在的名字应失败");

    // 3. 创建清零、容量准确、重复创建失败
    let seg = Segment::create(&name, 36).expect("create 36 bytes");
    assert_eq!(seg.size(), 36);
    let mut buf = [0xAAu8; 36];
    seg.read(0, &mut buf).unwrap();
    assert!(buf.iter().all(|&b| b == 0), "新创建内容应全部清零");

    assert!(Segment::create(&name, 36).is_err(), "同名重复创建应失败");
    assert!(Segment::create(&local_name, 36).is_err(), "Local\\ 别名重复创建应失败");

    // 4. 只读句柄能读不能写
    let ro = Segment::open(&local_name, false).expect("open readonly via Local\\ alias");
    assert_eq!(ro.size(), 36);
    assert!(ro.write(0, &[1, 2, 3, 4]).is_err(), "只读句柄写入应失败");
    assert!(ro.replace(0, &[1], None).is_err(), "只读句柄 replace 应失败");

    // 5. 空缓冲可以指向末尾
    seg.read(36, &mut []).expect("空缓冲读末尾应成功");
    seg.write(36, &[]).expect("空缓冲写末尾应成功");

    // 6. 写入有效数据后，偏移加长度溢出或越界不得改动数据
    seg.write(32, &[0x11, 0x22, 0x33, 0x44]).unwrap();
    assert!(seg.write(usize::MAX, &[0xFF]).is_err(), "偏移溢出应失败");
    assert!(seg.write(35, &[0xFF, 0xEE]).is_err(), "越界写入应失败");
    assert!(seg.write(37, &[]).is_err(), "超出末尾空写应失败");
    assert!(seg.read(35, &mut [0u8; 2]).is_err(), "越界读取应失败");

    let mut check = [0u8; 4];
    ro.read(32, &mut check).unwrap();
    assert_eq!(check, [0x11, 0x22, 0x33, 0x44], "越界写入不得改动已有数据");
}

#[test]
fn m6_mb10_repeated_lifecycle_and_platform_semantics() {
    let name = unique_name("mb10");

    // 反复创建、读写、关闭，并用不同容量重建
    for (i, &cap) in [16usize, 64, 8, 128, 36, 24, 100, 12].iter().enumerate() {
        let seg = Segment::create(&name, cap)
            .unwrap_or_else(|e| panic!("第 {i} 轮创建容量 {cap} 失败: {e}"));
        assert_eq!(seg.size(), cap);
        let marker = (i as u8).wrapping_add(1);
        seg.write(cap - 1, &[marker]).unwrap();
        let mut out = [0u8; 1];
        seg.read(cap - 1, &mut out).unwrap();
        assert_eq!(out[0], marker);
        drop(seg);
    }

    // Linux: 创建者正常关闭后名字消失，已打开的视图可继续访问
    #[cfg(target_os = "linux")]
    {
        let creator = Segment::create(&name, 32).unwrap();
        creator.write(0, b"hello").unwrap();
        let viewer = Segment::open(&name, true).unwrap();
        drop(creator);
        assert!(Segment::open(&name, false).is_err(), "Linux 创建者关闭后名字应消失");
        let mut out = [0u8; 5];
        viewer.read(0, &mut out).unwrap();
        assert_eq!(&out, b"hello", "已打开视图在创建者关闭后仍可读");
        viewer.write(5, b"!").unwrap();
        let mut bang = [0u8; 1];
        viewer.read(5, &mut bang).unwrap();
        assert_eq!(&bang, b"!");
    }

    // Windows: 最后一个持有者离开后，同名可用不同容量重建
    #[cfg(windows)]
    {
        let creator = Segment::create(&name, 32).unwrap();
        let viewer = Segment::open(&name, false).unwrap();
        drop(creator);
        assert!(
            Segment::create(&name, 64).is_err(),
            "仍有持有者时不能同名重建"
        );
        drop(viewer);
        let recreated = Segment::create(&name, 64).expect("最后持有者离开后应可用不同容量重建");
        assert_eq!(recreated.size(), 64);
    }
}
