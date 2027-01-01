//! 命令行：短的命令等它做完，长的留在后台，做完了告诉大模型。

use std::{
    sync::{Arc, Once},
    time::Duration,
};

use tokio::task::spawn_blocking;
use x_shell::Job;

use super::*;

/// 同时留在后台的最多这么多。
const MOST: usize = 10;
/// 不写等多久时等这么久。
const WAIT: u64 = 120;
const LONGEST: u64 = 600;

struct Running {
    id: u32,
    command: String,
    job: Arc<Job>,
    /// 做完了，已经告诉过大模型。
    told: bool,
}

/// 留在后台的命令。IDE 或者应用关掉时，它们跟着结束。
#[derive(Default)]
pub(super) struct Jobs {
    all: Vec<Running>,
    last: u32,
}

impl Jobs {
    /// 刚做完、还没有说过的，写成一段给大模型看的话。
    pub fn news(&mut self) -> Vec<String> {
        let mut news = Vec::new();
        for r in self.all.iter_mut().filter(|r| !r.told) {
            if let Some(code) = r.job.wait(Duration::ZERO) {
                r.told = true;
                let (id, what) = (r.id, &r.command);
                news.push(format!(
                    "后台的命令 {id} 做完了，退出码 {code}，用 command_output 看输出：{what}"
                ));
            }
        }
        news
    }

    /// 还有没说过结果的。
    pub fn waiting(&self) -> bool {
        self.all.iter().any(|r| !r.told)
    }

    /// 全部停掉。
    pub async fn stop(&mut self) {
        let all = std::mem::take(&mut self.all);
        let _ = spawn_blocking(move || drop(all)).await;
    }
}

/// 命令里能直接写 `x`、`xhost`：把它们所在的目录加进 PATH。
fn find_x() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let mut path: Vec<_> = crate::process::tool("x").parent().map(PathBuf::from).into_iter().collect();
        path.extend(std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()));
        if let Ok(path) = std::env::join_paths(path) {
            std::env::set_var("PATH", path);
        }
    });
}

async fn wait(job: &Arc<Job>, seconds: u64) -> (Option<i32>, String) {
    let job = job.clone();
    let work = spawn_blocking(move || {
        let code = job.wait(Duration::from_secs(seconds));
        (code, job.read())
    });
    work.await.unwrap_or((Some(1), "看不到它的输出".into()))
}

/// 做完的命令写成结果。
fn finished(code: i32, out: String) -> Outcome {
    let out = if out.trim().is_empty() { "没有输出。".into() } else { out };
    match code {
        0 => Ok(out),
        code => Err(format!("退出码 {code}。\n{out}")),
    }
}

impl Agent {
    pub(super) async fn command(
        &mut self,
        talk: &mut Talk,
        i: RunCommand,
    ) -> Result<Outcome, Stopped> {
        let folder = match (&i.folder, &self.app) {
            (Some(folder), _) => match computer::real(folder) {
                Ok(folder) => folder,
                Err(why) => return Ok(Err(why)),
            },
            (None, Some(app)) => app.root().into(),
            (None, None) => crate::settings::home(),
        };
        if self.jobs.all.len() >= MOST {
            return Ok(Err(format!("后台已经有 {MOST} 条命令，先用 command_output 停掉几条")));
        }
        talk.step("正在看这条命令能不能运行");
        let command = i.command.trim().to_string();
        let asked = command.clone();
        let look = spawn_blocking(move || match x_shell::refuse(&asked) {
            Some(why) => Err(why),
            None => Ok(x_shell::warns(&asked)),
        });
        let warning = match talk.or_stop(look).await? {
            Ok(Ok(warning)) => warning,
            Ok(Err(why)) => return Ok(Err(why)),
            Err(e) => return Ok(Err(format!("看不了这条命令：{e}"))),
        };
        let private = computer::may_show_secrets(&command);
        let warning = match (warning, private) {
            (Some(w), _) => Some(in_chinese(w).to_string()),
            (None, true) => Some("它可能看到存着的密码或者 key。".to_string()),
            (None, false) => None,
        };
        let mut grants = Grants::load();
        let mine = Granted { folder: folder.clone(), command: command.clone() };
        // 有危险的每次都问，说过以后都可以也一样。
        if warning.is_some() || !(self.free || grants.commands.contains(&mine)) {
            let place = folder.display();
            let mut question =
                format!("我要运行一条命令，用来{}：\n\n{command}\n\n在 {place} 里运行。", i.why);
            let mut choices = vec!["这次可以", "以后都可以", "不行"];
            if let Some(w) = &warning {
                question.push_str(&format!("\n\n注意：{w}"));
                choices.remove(1);
            }
            let last = choices.len() - 1;
            match talk.ask(&question, Vec::new(), &choices).await? {
                Answer::Choice(0) => {}
                Answer::Choice(n) if n < last => {
                    grants.commands.push(mine);
                    let _ = grants.save();
                }
                Answer::Choice(_) => return Ok(Err("用户不让运行".into())),
                Answer::Text(text) => return Ok(Err(format!("用户没有同意，他说：{text}"))),
            }
        }
        talk.step(format!("正在{}", i.why));
        find_x();
        let start = command.clone();
        let job = match spawn_blocking(move || Job::start(&start, &folder)).await {
            Ok(Ok(job)) => Arc::new(job),
            Ok(Err(why)) => return Ok(Err(why)),
            Err(e) => return Ok(Err(format!("运行不了命令：{e}"))),
        };
        let seconds = i.wait_seconds.unwrap_or(WAIT).min(LONGEST);
        let done = talk.or_stop(wait(&job, seconds)).await;
        let Ok((code, out)) = done else {
            let _ = spawn_blocking(move || job.stop()).await;
            return Err(Stopped);
        };
        if let Some(code) = code {
            // 它可能留了程序在后台，丢掉时一起结束。
            let _ = spawn_blocking(move || drop(job)).await;
            return Ok(finished(code, out));
        }
        self.jobs.last += 1;
        let id = self.jobs.last;
        self.jobs.all.push(Running { id, command, job, told: false });
        Ok(Ok(format!(
            "还在运行，编号 {id}，留在后台了。做完时会告诉你，也可以用 command_output 看新的输出、停掉它。\n{out}"
        )))
    }

    pub(super) async fn command_output(
        &mut self,
        talk: &mut Talk,
        i: CommandOutput,
    ) -> Result<Outcome, Stopped> {
        let Some(at) = self.jobs.all.iter().position(|r| r.id == i.id) else {
            let left: Vec<_> =
                self.jobs.all.iter().map(|r| format!("{}：{}", r.id, r.command)).collect();
            let left = if left.is_empty() { "没有".into() } else { left.join("\n") };
            return Ok(Err(format!("没有编号 {} 的命令。后台现在有：\n{left}", i.id)));
        };
        let job = self.jobs.all[at].job.clone();
        if i.stop {
            let done = self.jobs.all.remove(at);
            let out = spawn_blocking(move || {
                job.stop();
                drop(done);
                job.read()
            });
            return Ok(Ok(format!("停掉了。\n{}", out.await.unwrap_or_default())));
        }
        let seconds = i.wait_seconds.unwrap_or(0).min(LONGEST);
        if seconds > 0 {
            talk.step("正在等后台的命令");
        }
        // 用户按停止只是不等了，命令接着运行。
        let (code, out) = talk.or_stop(wait(&job, seconds)).await?;
        let Some(code) = code else {
            return Ok(Ok(format!("还在运行。\n{out}")));
        };
        let done = self.jobs.all.remove(at);
        let _ = spawn_blocking(move || drop((done, job))).await;
        Ok(finished(code, out))
    }
}

/// x_shell 的警告是英文的，窗口现在是中文的。新加的警告没有译文时原样显示。
fn in_chinese(warning: &str) -> &str {
    match warning {
        "erases a disk or a partition" => "会清空磁盘或者分区",
        "shuts down or restarts the computer, or signs out" => "会关机、重启或者注销",
        "deletes files" => "会删除文件",
        "changes the registry" => "会改注册表",
        "stops other programs or services" => "会停掉别的程序或者服务",
        "discards changes that are not committed" => "会丢掉没有提交的改动",
        "installs or uninstalls programs" => "会安装或者卸载程序",
        "changes system settings" => "会改系统的设置",
        "runs as administrator" => "会用管理员的身份运行",
        other => other,
    }
}
