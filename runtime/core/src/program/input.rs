//! 输入另在线程写。写入管道不等于程序读到，断管也不覆盖退出状态。
use super::*;
use std::process::ChildStdin;

pub(super) struct Writer(Arc<Mutex<InputPipe>>);

impl Writer {
    pub(super) fn start(mut pipe: ChildStdin, input: Vec<u8>) -> Self {
        let state = Arc::new(Mutex::new(InputPipe {
            requested: input.len() as u64,
            confirmed: None,
            failure: None,
        }));
        let writer = state.clone();
        thread::spawn(move || {
            let mut remaining = input.as_slice();
            while !remaining.is_empty() {
                // Windows 在长写中断管可能只给错误，即使对面已读到一部分。
                // 分段保留已确认前缀。失败的那段既不计数也不重放。
                let error = match pipe.write(&remaining[..remaining.len().min(4096)]) {
                    Ok(0) => io::Error::from(ErrorKind::WriteZero),
                    Ok(n) => {
                        remaining = &remaining[n..];
                        writer.lock().unwrap().confirmed =
                            Some((input.len() - remaining.len()) as u64);
                        continue;
                    }
                    Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                    Err(e) => e,
                };
                writer.lock().unwrap().failure = Some(Cause::io(&error));
                break;
            }
        });
        Self(state)
    }

    // 不等未关闭的后代管道，锁内没有 I/O。
    pub(super) fn snapshot(self) -> InputPipe {
        let progress = *self.0.lock().unwrap();
        debug_assert!(progress.confirmed.is_none_or(|n| n <= progress.requested));
        progress
    }
}
