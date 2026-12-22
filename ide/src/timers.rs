//! 定时要做的事。只有窗口开着时才会做，关着的时候错过的，下次打开时补做一次。

use std::{fs, path::PathBuf};

use serde::{Deserialize, Serialize};

use crate::{clock, settings::home};

/// 隔多久做一次。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Every {
    /// 每隔几分钟。
    Minutes(i64),
    /// 每天的第几分钟。
    Daily(i64),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Timer {
    pub id: u32,
    /// 到时候要做的事，原样交给智能体。
    pub task: String,
    /// 下一次，1970 年以来的秒数。
    pub next: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub every: Option<Every>,
}

impl Timer {
    fn line(&self) -> String {
        let when = match &self.every {
            None => clock::say(self.next),
            Some(Every::Minutes(n)) => format!("每 {n} 分钟，下一次 {}", clock::say(self.next)),
            Some(Every::Daily(n)) => format!("每天 {:02}:{:02}", n / 60, n % 60),
        };
        format!("{}. {when}：{}", self.id, self.task)
    }
}

/// 一个软件（或者 IDE）的所有定时。
pub struct Timers {
    file: PathBuf,
    list: Vec<Timer>,
}

/// 每次都要花钱请大模型来做，太密了用户会吃亏。
const LEAST: i64 = 5;
const MOST: usize = 20;

impl Timers {
    pub fn load(owner: &str) -> Self {
        let file = home().join("memory").join(format!("{owner}.timers.json"));
        let list = fs::read_to_string(&file).ok().and_then(|t| serde_json::from_str(&t).ok());
        Self { file, list: list.unwrap_or_default() }
    }

    fn save(&self) -> Result<(), String> {
        let text = serde_json::to_string_pretty(&self.list).expect("都能写成 JSON");
        fs::create_dir_all(self.file.parent().expect("在目录里"))
            .and_then(|()| fs::write(&self.file, text))
            .map_err(|e| format!("记不下定时：{e}"))
    }

    /// 加一个：过几分钟做一次，或者隔一段时间做。
    pub fn add(
        &mut self,
        task: &str,
        after: Option<i64>,
        every: Option<i64>,
        daily: Option<&str>,
    ) -> Result<String, String> {
        if task.trim().is_empty() {
            return Err("task 要写到时候做什么".into());
        }
        if self.list.len() >= MOST {
            return Err(format!("最多 {MOST} 个定时，先去掉不用的"));
        }
        let now = clock::now();
        let (next, every) = match (after, every, daily) {
            (Some(n), None, None) if (1..=60 * 24 * 60).contains(&n) => (now + n * 60, None),
            (Some(_), None, None) => return Err("after_minutes 是 1 到 86400".into()),
            (None, Some(n), None) if n >= LEAST => (now + n * 60, Some(Every::Minutes(n))),
            (None, Some(_), None) => return Err(format!("最密每 {LEAST} 分钟一次，每次都要花钱")),
            (None, None, Some(text)) => {
                let at = clock::minute_of(text).ok_or("daily_at 写成 09:00 这样")?;
                (clock::next_daily(now, at), Some(Every::Daily(at)))
            }
            _ => return Err("after_minutes、every_minutes、daily_at 只写一个".into()),
        };
        let id = self.list.iter().map(|t| t.id).max().unwrap_or(0) + 1;
        let timer = Timer { id, task: task.trim().into(), next, every };
        let line = timer.line();
        self.list.push(timer);
        self.save()?;
        Ok(line)
    }

    pub fn remove(&mut self, id: u32) -> Result<(), String> {
        let before = self.list.len();
        self.list.retain(|t| t.id != id);
        if self.list.len() == before {
            return Err(format!("没有第 {id} 个定时"));
        }
        self.save()
    }

    pub fn show(&self) -> String {
        self.list.iter().map(Timer::line).collect::<Vec<_>>().join("\n")
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    /// 还有多少秒到下一个。
    pub fn wait(&self) -> Option<u64> {
        self.list.iter().map(|t| (t.next - clock::now()).max(0) as u64).min()
    }

    /// 拿出一个到点的，并定好它的下一次。
    pub fn due(&mut self) -> Option<Timer> {
        let now = clock::now();
        let at = self.list.iter().position(|t| t.next <= now)?;
        let timer = self.list[at].clone();
        match timer.every {
            None => {
                self.list.remove(at);
            }
            // 从现在算起，错过很多次也只补一次。
            Some(Every::Minutes(n)) => self.list[at].next = now + n * 60,
            Some(Every::Daily(n)) => self.list[at].next = clock::next_daily(now, n),
        }
        // 存不下最多是下次打开时再做一遍。
        let _ = self.save();
        Some(timer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn due_once_or_again() {
        let file = std::env::temp_dir().join(format!("xide-timers-{}.json", std::process::id()));
        let mut timers = Timers { file: file.clone(), list: Vec::new() };
        assert!(timers.add("喝水", None, Some(1), None).is_err());
        assert!(timers.add("喝水", Some(1), Some(10), None).is_err());
        timers.add("喝水", None, Some(30), None).unwrap();
        timers.add("开会", Some(5), None, None).unwrap();
        assert!(timers.due().is_none());
        assert!(timers.wait().unwrap() > 200);
        for t in &mut timers.list {
            t.next = 0;
        }
        assert_eq!(timers.due().unwrap().task, "喝水");
        assert_eq!(timers.due().unwrap().task, "开会");
        assert!(timers.due().is_none());
        assert_eq!(timers.list.len(), 1);
        assert!(timers.remove(9).is_err());
        timers.remove(1).unwrap();
        assert!(timers.is_empty());
        fs::remove_file(file).unwrap();
    }
}
