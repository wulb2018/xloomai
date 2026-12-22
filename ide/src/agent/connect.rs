//! 用外面的工具（MCP 服务）。工具的说明不放进对话的开头，要用时再看，免得接得越多越贵。

use std::{collections::HashMap, sync::Arc, time::Duration};

use tokio::task::spawn_blocking;
use x_mcp::{Config, Content as Part, Server};

use super::*;
use crate::connect;

/// 用 `npx` 启动的第一次要先下载。
const START: Duration = Duration::from_secs(120);
const CALL: Duration = Duration::from_secs(300);
/// 说明里最多留这么多字，再长的多半是整本手册。
const ABOUT: usize = 2000;

/// 连着的服务。设置改了，或者它自己退出了，下次用时重新连。
#[derive(Default)]
pub(super) struct Servers(HashMap<String, (Config, Arc<Server>)>);

impl Servers {
    async fn get(&mut self, name: &str) -> Result<Arc<Server>, String> {
        let config = connect::config(name)?;
        if let Some((old, server)) = self.0.get(name) {
            if *old == config && server.is_running() {
                return Ok(server.clone());
            }
        }
        self.0.remove(name);
        let start = config.clone();
        let server = spawn_blocking(move || Server::start(&start, START)).await;
        let server = Arc::new(server.map_err(|e| format!("连不上 {name}：{e}"))??);
        self.0.insert(name.into(), (config, server.clone()));
        Ok(server)
    }
}

fn tool_list(server: &Server) -> String {
    let tools = server.tools();
    if tools.is_empty() {
        return "它没有工具。".into();
    }
    let one = |t: x_mcp::Tool| {
        let mut about: String = t.description.chars().take(ABOUT).collect();
        if about.len() < t.description.len() {
            about.push('…');
        }
        format!("## {}\n{about}\n参数：{}\n\n", t.name, t.input_schema)
    };
    tools.into_iter().map(one).collect()
}

impl Agent {
    pub(super) async fn connectors(
        &mut self,
        talk: &mut Talk,
        i: Connectors,
    ) -> Result<Outcome, Stopped> {
        let name = i.name.clone().unwrap_or_default();
        Ok(match i.action.as_str() {
            "list" => connect::show().map(|all| {
                if all.is_empty() { "还没有接。".into() } else { format!("{all}用 tools 看一个有哪些工具。") }
            }),
            "tools" => {
                talk.step(format!("正在连 {name}"));
                talk.or_stop(self.servers.get(&name)).await?.map(|s| tool_list(&s))
            }
            "remove" => {
                self.servers.0.remove(&name);
                connect::remove(&name).map(|()| "去掉了。".into())
            }
            "add" => {
                let server = match (i.command, i.url) {
                    (Some(command), None) => {
                        json!({"command": command, "args": i.args, "env": i.env})
                    }
                    (None, Some(url)) => json!({"type": "http", "url": url, "headers": i.headers}),
                    _ => return Ok(Err("add 要写 command 或者 url，只写一个".into())),
                };
                return self.connect(talk, &name, &i.why.unwrap_or_default(), server).await;
            }
            other => Err(format!("没有 {other} 这个做法，只有 list、tools、add、remove")),
        })
    }

    /// 接一个新的：先问用户，要 key 的等他存好，连得上才算数。
    async fn connect(
        &mut self,
        talk: &mut Talk,
        name: &str,
        why: &str,
        server: Value,
    ) -> Result<Outcome, Stopped> {
        let what = connect::about(&server);
        let how = if server.get("url").is_some() {
            format!("它会连上 {what}，我用它时写的内容会发过去。")
        } else {
            format!("它会在你的电脑上运行这个程序，和你自己运行一样，什么都能做：\n{what}")
        };
        let question = format!("我要接上别人做的工具“{name}”，用来{why}。{how}\n\n信得过它再同意。");
        match talk.ask(&question, Vec::new(), &["可以", "不行"]).await? {
            Answer::Choice(0) => {}
            Answer::Choice(_) => return Ok(Err("用户不让接".into())),
            Answer::Text(text) => return Ok(Err(format!("用户没有同意，他说：{text}"))),
        }
        if let Err(e) = connect::add(name, server) {
            return Ok(Err(e));
        }
        let done = self.try_connect(talk, name, why).await;
        if !matches!(done, Ok(Ok(_))) {
            let _ = connect::remove(name);
        }
        done
    }

    async fn try_connect(
        &mut self,
        talk: &mut Talk,
        name: &str,
        why: &str,
    ) -> Result<Outcome, Stopped> {
        match connect::key(name) {
            Ok(None) => {}
            Ok(Some((key, host))) => {
                let want = KeyWanted { name: key, host, why: why.into() };
                if let Err(e) = self.key(talk, &want).await? {
                    return Ok(Err(e));
                }
            }
            Err(e) => return Ok(Err(e)),
        }
        talk.step(format!("正在连 {name}，第一次可能要先下载"));
        let done = talk.or_stop(self.servers.get(name)).await?;
        Ok(done.map(|s| format!("接上了，它有这些工具：\n\n{}", tool_list(&s))))
    }

    pub(super) async fn use_connector(
        &mut self,
        talk: &mut Talk,
        i: UseConnector,
    ) -> Result<Outcome, Stopped> {
        let mut grants = Grants::load();
        let mine = format!("{}/{}", i.name, i.tool);
        if !self.free && !grants.tools.contains(&mine) {
            let args: String = trial::plain(&i.args).chars().take(600).collect();
            let question = format!("我要用“{}”的 {}，用来{}：\n\n{args}", i.name, i.tool, i.why);
            match talk.ask(&question, Vec::new(), &["这次可以", "以后都可以", "不行"]).await? {
                Answer::Choice(0) => {}
                Answer::Choice(1) => {
                    grants.tools.push(mine);
                    let _ = grants.save();
                }
                Answer::Choice(_) => return Ok(Err("用户不让用".into())),
                Answer::Text(text) => return Ok(Err(format!("用户没有同意，他说：{text}"))),
            }
        }
        talk.step(format!("正在{}", i.why));
        let server = match talk.or_stop(self.servers.get(&i.name)).await? {
            Ok(server) => server,
            Err(e) => return Ok(Err(e)),
        };
        let (tool, args) = (i.tool.clone(), i.args);
        let call = spawn_blocking(move || server.call(&tool, args, CALL));
        let parts = match talk.or_stop(call).await? {
            Ok(Ok(parts)) => parts,
            Ok(Err(e)) => return Ok(Err(e)),
            Err(e) => return Ok(Err(format!("{} 出错：{e}", i.tool))),
        };
        let mut text = String::new();
        for part in parts {
            match part {
                Part::Text(t) => text.push_str(&format!("{t}\n")),
                Part::Picture(data) => {
                    text.push_str("（图在后面）\n");
                    self.show(format!("{} 给的图", i.tool), data);
                }
            }
        }
        Ok(Ok(text))
    }
}
