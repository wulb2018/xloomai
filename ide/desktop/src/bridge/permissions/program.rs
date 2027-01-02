//! Native foreground queries. Only a reviewed, bundled CLI can be remembered.
use super::{json, why, Host, Kind, Result, Session, Value, stale_message, STRAND, WAIT};
use std::{
    fs::File,
    path::{Path, PathBuf},
    sync::Arc,
    thread::{self, JoinHandle},
    time::Instant,
};
use x_runtime::consent::{Book, Completion, Launch, Subject};

pub(super) struct Plan {
    pub executable: PathBuf,
    pub directory: PathBuf,
    pub args: Vec<String>,
    pub command: String,
}

impl Plan {
    pub fn decode(kind: Kind, bin: &Path, raw: &str) -> Result<([String; 6], Self)> {
        let [project, publisher, model, folder, id, source, tool, exe, argv, command]: [String;
            10] = serde_json::from_str(raw).map_err(why)?;
        let path = bin.join("x.exe");
        let args: Vec<String> = serde_json::from_str(&argv).map_err(why)?;
        // Match whole argument vectors. Do not resolve through PATH, parse
        // PowerShell tokens, or run another executable with the same basename.
        let audited = match args
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>()
            .as_slice()
        {
            ["--help"] => "x --help",
            ["--version"] => "x --version",
            ["doctor"] => "x doctor",
            ["doctor", "--json"] => "x doctor --json",
            _ => return Err(stale_message().into()),
        };
        if Path::new(&exe) != path
            || !path.is_absolute()
            || !matches!(kind,Kind::Command if tool=="command" && command==audited)
                && !matches!(kind,Kind::Program if tool=="run_program" && command.is_empty())
        {
            return Err(stale_message().into());
        }
        let directory = PathBuf::from(&folder);
        Ok((
            [project, publisher, model, folder, id, source],
            Self {
                executable: path,
                directory,
                args,
                command,
            },
        ))
    }

    pub fn launch(&self) -> Launch<'_> {
        Launch {
            executable: &self.executable,
            directory: &self.directory,
            args: &self.args,
            timeout_ms: 5000,
            background: false,
            reviewed_foreground: true,
        }
    }
}

pub(super) struct Running {
    worker: JoinHandle<Result<Completion>>,
    book: Arc<Book>,
    host: Host,
    serial: i64,
    proof: Value,
    identity: Value,
    _config: File,
}

impl Running {
    pub fn start(
        book: Book,
        host: Host,
        serial: i64,
        proof: Value,
        identity: Value,
        config: File,
        subject: &Subject<'_>,
        plan: Plan,
    ) -> Result<Self> {
        let book = Arc::new(book);
        let service = Arc::clone(&book);
        let [principal, publisher, app, version, purpose] = [
            subject.principal,
            subject.publisher,
            subject.app,
            subject.version,
            subject.purpose,
        ]
        .map(str::to_owned);
        let (policy_version, generation) = (subject.policy_version, subject.generation);
        let worker = thread::Builder::new()
            .name("studio-query".into())
            .spawn(move || {
                let subject = Subject {
                    principal: &principal,
                    publisher: &publisher,
                    app: &app,
                    version: &version,
                    purpose: &purpose,
                    policy_version,
                    generation,
                    verified: true,
                    sensitive: false,
                    delegated: false,
                    preview: false,
                };
                service.run(serial, &subject, &plan.launch()).map_err(why)
            })
            .map_err(why)?;
        Ok(Self {
            book,
            host,
            serial,
            worker,
            proof,
            identity,
            _config: config,
        })
    }

    fn cancel(mut self) -> Result<()> {
        // Closing an active query also withdraws this approval on both sides.
        let provider = self.book.withdraw(self.serial);
        let saved = self
            .host
            .query(STRAND, "withdraw", json!({"serial":self.serial}))
            .and_then(|ok| {
                if ok == true {
                    self.host.save_history()
                } else {
                    Err(stale_message().into())
                }
            });
        let _ = self.worker.join();
        if provider.is_err()
            || !self.book.drain(self.serial, WAIT).unwrap_or(false)
            || saved.is_err()
        {
            return Err(x_ide_text::t!("停止后撤销结果未确认，请核对授权记录。").into());
        }
        Ok(())
    }
}

impl Session {
    pub(in crate::bridge) fn stop_native(&mut self) -> Result<()> {
        self.stop_connector()?;
        self.history.running.take().map_or(Ok(()), Running::cancel)
    }

    pub(in crate::bridge) fn poll_native(&mut self) -> Result<bool> {
        let Some(running) = self.history.running.as_ref() else {
            return Ok(false);
        };
        if !running.worker.is_finished() {
            return Ok(true);
        }
        let Some(mut job) = self.history.running.take() else {
            return Err(stale_message().into());
        };
        let result = job.worker.join().ok().and_then(Result::ok);
        let mut args = job.identity;
        args["confirmed"] = json!(false);
        args["code"] = json!(-1);
        args["output"] = json!("");
        args["errors"] = json!("");
        if let Some(answer) =
            result.filter(|r| !r.truncated && r.out.len() <= 65536 && r.err.len() <= 65536)
        {
            if job
                .host
                .query(STRAND, "used", json!({"proof":job.proof}))
                .is_ok_and(|v| v == true)
                && job.host.save_history().is_ok()
            {
                args["confirmed"] = json!(true);
                args["code"] = json!(answer.code);
                args["output"] = json!(String::from_utf8_lossy(&answer.out));
                args["errors"] = json!(String::from_utf8_lossy(&answer.err));
            }
        }
        self.studio
            .as_mut()
            .ok_or(stale_message())?
            .turn("native_result", args, 600000)?;
        self.poll = Some(Instant::now());
        Ok(true)
    }
}
