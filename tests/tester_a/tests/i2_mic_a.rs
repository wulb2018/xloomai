//! I2 测试：录音 x_mic（MC1–MC3、MC5）。
#![cfg(target_arch = "x86_64")]

#[test]
fn i2_mic_platform_and_recording_checks() {
    #[cfg(not(windows))]
    {
        // MC5: Linux 上能编译，start 返回英文提示
        let err = x_mic::start()
            .err()
            .expect("非 Windows 系统 start 应返回错误");
        assert!(
            err.contains("recording is not supported on this system yet"),
            "非 Windows 错误信息不符: {err}"
        );
    }

    #[cfg(windows)]
    {
        use std::thread;
        use std::time::Duration;

        // 无麦克风的机器按范围要求跳过并打印说明
        let rec = match x_mic::start() {
            Ok(r) => r,
            Err(e) if e.contains("no microphone was found") || e.contains("does not allow recording") => {
                eprintln!("[SKIP MC1-MC3] {e}");
                return;
            }
            Err(e) => panic!("x_mic::start 意外失败: {e}"),
        };

        // MC1 & MC2: 录 1 秒，level 一直在 0..=1，WAV 头部各字段正确
        for _ in 0..10 {
            let lv = rec.level();
            assert!((0.0..=1.0).contains(&lv), "level 越界: {lv}");
            thread::sleep(Duration::from_millis(100));
        }
        let wav = rec.finish().expect("录 1 秒应成功返回 WAV");
        assert!(wav.len() > 44);
        assert_eq!(&wav[0..4], b"RIFF");
        let riff_size = u32::from_le_bytes(wav[4..8].try_into().unwrap()) as usize;
        assert_eq!(riff_size + 8, wav.len());
        assert_eq!(&wav[8..16], b"WAVEfmt ");
        let audio_fmt = u16::from_le_bytes(wav[20..22].try_into().unwrap());
        let channels = u16::from_le_bytes(wav[22..24].try_into().unwrap());
        let sample_rate = u32::from_le_bytes(wav[24..28].try_into().unwrap());
        let bits = u16::from_le_bytes(wav[34..36].try_into().unwrap());
        let data_size = u32::from_le_bytes(wav[40..44].try_into().unwrap()) as usize;
        assert_eq!(audio_fmt, 1, "PCM");
        assert_eq!(channels, 1, "单声道");
        assert_eq!(sample_rate, 16_000, "16 kHz");
        assert_eq!(bits, 16, "16 位");
        assert_eq!(data_size + 44, wav.len());
        let secs = data_size as f64 / (16_000.0 * 2.0);
        assert!(
            (secs - 1.0).abs() < 0.35,
            "录制时长应接近 1 秒，实际 {secs:.3}s"
        );

        // MC3: 丢掉以后马上能再开始，反复开关不崩溃
        for _ in 0..5 {
            let r = x_mic::start().expect("重复启动应成功");
            drop(r);
        }
    }
}
