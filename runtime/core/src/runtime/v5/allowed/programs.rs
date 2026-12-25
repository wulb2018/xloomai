//! `std.process.Program@1`：运行放行的程序。
use super::*;
use crate::child::Stop;
use crate::program::{self, Failure};

struct Asked {
    call: program::Call,
    folder: Option<String>,
}

fn request(data: &[u8]) -> Option<Asked> {
    let mut input = Input::new(data);
    input.count()?; // 记录的长度
    let args = input.strings()?;
    let folder = input.option()?;
    let data = input.bytes()?;
    let limit = Duration::from_nanos(input.i64()?.try_into().unwrap_or(0));
    let call = program::Call {
        args,
        folder: None,
        input: data,
        limit,
    };
    Some(Asked { call, folder })
}

fn answer(done: &Result<program::Output, Failure>) -> Vec<u8> {
    let mut out = Output::default();
    out.0.push(done.is_err().into());
    match done {
        Ok(done) => out.record(|o| {
            o.0.extend(done.code.to_le_bytes());
            o.bytes(&done.out).bytes(&done.err);
            o.0.push(done.is_cut.into());
        }),
        Err(Failure::Denied(why)) => out.u32(0).record(|o| {
            o.string(why);
        }),
        Err(Failure::Timeout) => out.u32(1).record(|_| {}),
        Err(Failure::Failed(why)) => out.u32(2).record(|o| {
            o.string(why);
        }),
    }
    out.0
}

/// 调用不再等结果时，结束正在运行的程序。
struct Cancel(Arc<Stop>);
impl Drop for Cancel {
    fn drop(&mut self) {
        self.0.now()
    }
}

impl Call<'_> {
    pub(super) async fn run_program(
        &mut self,
        site: Arc<Site>,
        member: usize,
        input: &Slot,
        mem: Vec<u8>,
    ) -> Result<Reply, String> {
        let What::Program(program) = &site.what else {
            return Err("std.process 的提供方不对".into());
        };
        if member == 0 {
            return Ok(Reply::text(&program.place()));
        }
        let Ok(data) = Contract::Program.abi().1.encode(input, mem) else {
            let why = Failure::Failed("给程序的参数和输入太多".into());
            return Ok(Reply::Done(answer(&Err(why))));
        };
        let Asked { mut call, folder } = request(&data).ok_or("std.process 的参数无效")?;
        drop(data);
        let Some(turn) = self.turn(&site).await else {
            return Ok(Reply::Cancelled);
        };
        let folders = if folder.is_some() {
            let st = self.vm.st();
            st.strands
                .get(&self.vm.id)
                .map(|strand| st.allowed.folders(strand, self.undo))
                .unwrap_or_default()
        } else {
            vec![]
        };
        let undo = self.undo;
        let signal = turn.stop.clone();
        let cancel = Cancel(Arc::default());
        let stop = cancel.0.clone();
        let program = program.clone();
        let work = move || {
            let _directory;
            if let Some(place) = folder {
                // 目录检查和整个子进程也占用选中的文件夹授权。
                let found = folders.iter().find_map(|site| {
                    let What::Folder(f) = &site.what else {
                        return None;
                    };
                    let guard = site.gate.enter(undo, turn.stop.clone(), None)?;
                    Some((f.holds(&place)?, guard))
                });
                let (real, guard) = found.ok_or_else(|| {
                    Failure::Denied(format!("没有把 {place} 放行给这根线，或者没有这个文件夹"))
                })?;
                _directory = guard;
                call.folder = Some(real);
            }
            let _turn = turn;
            program.run(call, &stop)
        };
        // 可能运行一个小时，不占公用的线程。
        let (send, mut done) = tokio::sync::oneshot::channel();
        let spawned = std::thread::Builder::new()
            .name("x-run".into())
            .spawn(move || send.send(work()));
        if let Err(e) = spawned {
            let why = Failure::Failed(format!("宿主开不了新线程：{e}"));
            return Ok(Reply::Done(answer(&Err(why))));
        }
        let Some(done) = signal.until(&mut done).await else {
            // 等它们都结束，线停下以后就没有留下的程序。
            cancel.0.now();
            let _ = done.await;
            return Ok(Reply::Cancelled);
        };
        let done = done.unwrap_or_else(|_| Err(Failure::Failed("宿主出错".into())));
        Ok(Reply::Done(answer(&done)))
    }
}
