//! 两种 Program@1 的放行、启动和回收只走一次，按调用方合同交付。
use super::*;
use crate::child::Stop;
use crate::program::{self, Cause, Detail, Failure, Reason, Report, Stage, StopReason};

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

enum Completion {
    Done(Report),
    Cancelled(Detail),
}

impl Call<'_> {
    pub(super) async fn run_program(
        &mut self,
        site: Arc<Site>,
        contract: Contract,
        member: usize,
        input: &Slot,
        mem: Vec<u8>,
    ) -> Result<Reply, String> {
        let What::Program(program, _) = &site.what else {
            return Err("wrong provider for std.process".into());
        };
        if member == 0 {
            return Ok(Reply::text(&program.place()));
        }
        let codec = &contract.abi().1;
        match self
            .run_detailed(&site, program.clone(), codec, input, mem)
            .await?
        {
            Completion::Cancelled(detail) => {
                debug_assert!(detail.cancelled);
                Ok(Reply::Cancelled)
            }
            Completion::Done(report) if contract == Contract::SystemProgram => {
                system_program::answer(report, codec.byte_limit())
            }
            Completion::Done(report) => Ok(Reply::Done(answer(&report.result))),
        }
    }

    async fn run_detailed(
        &mut self,
        site: &Site,
        program: Arc<Program>,
        codec: &Codec,
        input: &Slot,
        mem: Vec<u8>,
    ) -> Result<Completion, String> {
        let Ok(data) = codec.encode(input, mem) else {
            let why =
                Failure::Failed("too many arguments and too much input for the program".into());
            let d = Detail::before(Stage::Arguments, Cause::library(Reason::TooLarge));
            return Ok(Completion::Done(d.failed(why)));
        };
        let Asked { mut call, folder } =
            request(&data).ok_or("invalid argument for std.process")?;
        drop(data);
        let Some(turn) = self.turn(site).await else {
            let d = Detail::before(Stage::Queue, Cause::library(Reason::Cancelled));
            return Ok(Completion::Cancelled(d.cancelled()));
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
        let work = move || {
            let _directory;
            if let Some(place) = folder {
                // 目录检查和整个子进程也占用选中的文件夹授权。
                let found = folders.iter().find_map(|site| {
                    let What::Folder(f, _) = &site.what else {
                        return None;
                    };
                    let guard = site.gate.enter(undo, turn.stop.clone(), None)?;
                    Some((f.holds(&place)?, guard))
                });
                let Some((real, guard)) = found else {
                    let why = Failure::Denied(format!(
                        "{place} is not granted to this strand, or the folder does not exist"
                    ));
                    return Detail::before(Stage::Directory, Cause::denied()).failed(why);
                };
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
            .spawn(move || {
                let _ = send.send(work());
            });
        if let Err(e) = spawned {
            let why = Failure::Failed(format!("the host cannot start a new thread: {e}"));
            return Ok(Completion::Done(
                Detail::before(Stage::Worker, Cause::io(&e)).failed(why),
            ));
        }
        let lost = |_| Detail::lost_worker().failed(Failure::Failed("host error".into()));
        let Some(done) = signal.until(&mut done).await else {
            // 仍按原规则等待回收。取消交付与孩子实际退出状态分别记录。
            let requested = cancel.0.stop_running();
            let mut d = done.await.unwrap_or_else(lost).detail.cancelled();
            if requested {
                d.stop = Some(StopReason::Cancelled);
            }
            return Ok(Completion::Cancelled(d));
        };
        Ok(Completion::Done(done.unwrap_or_else(lost)))
    }
}
