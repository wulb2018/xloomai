//! 写代码的循环：把用户的话交给大模型，执行它要的工具，直到它说做完了。

use std::{collections::BTreeSet, future::Future, time::Duration};

use serde::{de::DeserializeOwned, Deserialize};
use serde_json::{json, Value};
use tokio::{sync::mpsc::UnboundedReceiver, time::sleep};

use crate::{
    apps::{all, App, Image, State},
    host::{Host, Permits},
    model::{Call, Chat, Delta, Failure, Input, Stop, Tool},
    process,
    settings::{group, Settings},
    ui::{Action, Command, Event, Mode},
};

/// 一次要求最多来回多少轮，防止没完没了地花钱。
const MAX_TURNS: usize = 80;
/// 对话长到这么多就重新开始。源码都在磁盘上，不会丢东西。
const MAX_TOKENS: i64 = 300_000;
/// 工具的结果最多给大模型看多少字。
const MAX_RESULT: usize = 40_000;

const SKILL: &str = include_str!("../../skills/x-lang/SKILL.md");
const MANUALS: [(&str, &str); 6] = [
    ("apps", include_str!("../../skills/x-lang/references/apps.md")),
    ("network", include_str!("../../skills/x-lang/references/network.md")),
    ("stdlib", include_str!("../../skills/x-lang/references/stdlib.md")),
    ("strands", include_str!("../../skills/x-lang/references/strands.md")),
    ("testing", include_str!("../../skills/x-lang/references/testing.md")),
    ("diagnostics", include_str!("../../skills/x-lang/references/diagnostics.md")),
];

/// 用户按了停止。
pub struct Stopped;

/// 和用户说话。正在做事时用户也可能说话，先记着，下一轮一起告诉大模型。
pub struct Talk {
    send: Box<dyn Fn(Event)>,
    hear: UnboundedReceiver<Command>,
    extra: Vec<String>,
    asked: u32,
}

enum Answer {
    Choice(usize),
    Text(String),
}

impl Talk {
    pub fn new(send: impl Fn(Event) + 'static, hear: UnboundedReceiver<Command>) -> Self {
        Self { send: Box::new(send), hear, extra: Vec::new(), asked: 0 }
    }

    pub fn say(&self, event: Event) {
        (self.send)(event);
    }

    fn step(&self, text: impl Into<String>) {
        self.say(Event::Step(text.into()));
    }

    async fn stopped(&mut self) -> Stopped {
        loop {
            match self.hear.recv().await {
                // 窗口关了也算停止。
                None | Some(Command::Stop) => return Stopped,
                Some(Command::Submit(text)) => self.extra.push(text),
                Some(Command::Mic | Command::Answer(..)) => {}
            }
        }
    }

    /// 用户的下一个动作。窗口关了返回 `None`。
    pub async fn hear(&mut self) -> Option<Command> {
        self.hear.recv().await
    }

    /// 等一件事做完，用户按停止就不等了。
    pub async fn or_stop<T>(&mut self, work: impl Future<Output = T>) -> Result<T, Stopped> {
        tokio::select! {
            biased;
            stopped = self.stopped() => Err(stopped),
            done = work => Ok(done),
        }
    }

    /// 问用户，等他按按钮，或者直接打字回答。`first` 是排在前面的别的按钮。
    async fn ask(
        &mut self,
        text: &str,
        first: Vec<(String, Action)>,
        choices: &[&str],
    ) -> Result<Answer, Stopped> {
        self.asked += 1;
        let id = self.asked;
        let mut buttons = first;
        buttons.extend(
            choices.iter().enumerate().map(|(i, c)| (c.to_string(), Action::Answer(id, i))),
        );
        self.say(Event::Say(text.into()));
        self.say(Event::Buttons(buttons));
        let answer = loop {
            match self.hear.recv().await {
                None | Some(Command::Stop) => break Err(Stopped),
                Some(Command::Answer(n, i)) if n == id => break Ok(Answer::Choice(i)),
                Some(Command::Submit(text)) => break Ok(Answer::Text(text)),
                _ => {}
            }
        };
        self.say(Event::Buttons(Vec::new()));
        answer
    }
}

pub struct Agent {
    chat: Option<Chat>,
    /// 这次对话用的设置。用户改了设置就换一个新的对话。
    settings: Settings,
    tokens: i64,
    state: State,
    app: Option<App>,
    host: Option<(String, Host)>,
    /// 应用的网页。
    pages: Vec<String>,
    /// 用户现在说的这句。打开应用以后记在它名下。
    asking: String,
}

type Outcome = Result<String, String>;

impl Default for Agent {
    fn default() -> Self {
        let state = State::load();
        let app = state.current.as_deref().and_then(|name| App::open(name).ok());
        Self {
            chat: None,
            settings: Settings::default(),
            tokens: 0,
            state,
            app,
            host: None,
            pages: Vec::new(),
            asking: String::new(),
        }
    }
}

impl Agent {
    /// 处理用户的一句话，做完才返回。
    pub async fn handle(&mut self, talk: &mut Talk, text: String) {
        talk.say(Event::Mode(Mode::Working));
        talk.step("正在想");
        talk.extra.clear();
        let settings = Settings::load();
        let ready = matches!(&settings, Ok(s) if s.model.is_some());
        if !ready {
            // 刚打的字还给用户，设置好以后直接按回车就行。
            talk.say(Event::Input(text));
            talk.say(Event::Mode(Mode::Idle));
            match settings {
                Err(why) => talk.say(Event::Say(why)),
                Ok(_) => show_setup(talk, "还没有设置大模型。"),
            }
            return;
        }
        let settings = settings.unwrap_or_default();
        if settings != self.settings || self.tokens > MAX_TOKENS {
            self.chat = None;
            self.settings = settings;
        }
        let end = self.work(talk, &text).await;
        talk.say(Event::Mode(Mode::Idle));
        match end {
            Ok(Ok(said)) => talk.say(Event::Say(said)),
            Ok(Err(failure)) => {
                // 出错的对话接着用多半还是错，下次重新开始。
                self.chat = None;
                if failure.key {
                    talk.say(Event::Input(text));
                    show_setup(talk, &format!("{}。", failure.why));
                } else {
                    talk.say(Event::Say(format!("没有做完：{}", failure.why)));
                }
            }
            Err(Stopped) => talk.say(Event::Say("已经停下。写好的部分都留着。".into())),
        }
        if !self.pages.is_empty() && self.running() {
            let open = |url: &String| ("打开应用".to_string(), Action::Open(url.clone()));
            talk.say(Event::Buttons(self.pages.iter().map(open).collect()));
        }
    }

    /// 关窗口时调用。
    pub async fn close(&mut self) {
        if let Some((_, host)) = self.host.take() {
            host.stop().await;
        }
    }

    fn running(&mut self) -> bool {
        self.host.as_mut().is_some_and(|(_, h)| h.is_running())
    }

    async fn work(
        &mut self,
        talk: &mut Talk,
        text: &str,
    ) -> Result<Result<String, Failure>, Stopped> {
        let mut input = vec![Input::User(self.first_words(text))];
        self.asking = text.chars().take(500).collect();
        self.remember();
        let mut tries = 0;
        let mut too_long = 0;
        for _ in 0..MAX_TURNS {
            let chat = match &mut self.chat {
                Some(chat) => chat,
                None => {
                    let service = self.settings.model.as_ref().expect("调用前检查过");
                    match Chat::new(service, &system(), &tools()) {
                        Ok(chat) => self.chat.insert(chat),
                        Err(failure) => return Ok(Err(failure)),
                    }
                }
            };
            input.extend(talk.extra.drain(..).map(Input::User));
            if !input.is_empty() {
                chat.add(std::mem::take(&mut input));
            }
            let mut progress = Progress::default();
            let turn = {
                // 边收边报进度，同时听着用户有没有按停止。
                let (to, mut from) = tokio::sync::mpsc::unbounded_channel();
                let mut on = |d: Delta| {
                    let _ = to.send(d);
                };
                let turn = chat.turn(&mut on);
                tokio::pin!(turn);
                loop {
                    tokio::select! {
                        biased;
                        Some(d) = from.recv() => {
                            if let Some(e) = progress.see(d) {
                                talk.say(e);
                            }
                        }
                        done = &mut turn => break done,
                        heard = talk.hear.recv() => match heard {
                            None | Some(Command::Stop) => return Err(Stopped),
                            Some(Command::Submit(text)) => talk.extra.push(text),
                            _ => {}
                        },
                    }
                }
            };
            let reply = match turn {
                Ok(reply) => reply,
                Err(failure) if failure.again && tries < 4 => {
                    let wait = [2, 5, 15, 30][tries];
                    tries += 1;
                    talk.step(format!("{}。{wait} 秒后再试", failure.why));
                    talk.or_stop(sleep(Duration::from_secs(wait))).await?;
                    continue;
                }
                Err(failure) => return Ok(Err(failure)),
            };
            tries = 0;
            self.tokens = reply.tokens;
            match reply.stop {
                Stop::Done if talk.extra.is_empty() => {
                    let said = reply.text.trim();
                    return Ok(Ok(if said.is_empty() { "做完了。" } else { said }.to_string()));
                }
                // 说完了，但是用户又补充了要求，接着做。
                Stop::Done | Stop::Pause => {}
                Stop::Tools => {
                    talk.step("正在做下一步");
                    input = self.run_all(talk, reply.calls).await?;
                }
                Stop::Length if too_long < 3 => {
                    too_long += 1;
                    let text = "上一次的回答太长，被截断了，里面的工具都没有执行。\
                                把文件拆小，一次只写一个。";
                    input.push(Input::User(text.into()));
                }
                Stop::Length => return Ok(Err(Failure::new("回答总是太长"))),
                Stop::Refused => return Ok(Err(Failure::new("大模型不愿意做这件事，换个说法试试"))),
                Stop::Full => return Ok(Err(Failure::new("对话太长了，再说一次就会重新开始"))),
                Stop::Other(why) => {
                    return Ok(Err(Failure::new(&format!("大模型意外停下（{why}），再试一次"))))
                }
            }
        }
        Ok(Err(Failure::new("来回太多次还没做好。可以把要求拆小一点，再说一次")))
    }

    /// 记下对这个应用提过的要求，对话重新开始时告诉大模型。
    fn remember(&mut self) {
        if let Some(app) = &self.app {
            let asked = &mut self.state.apps.entry(app.name.clone()).or_default().asked;
            if asked.last() == Some(&self.asking) {
                return;
            }
            asked.push(self.asking.clone());
            let extra = asked.len().saturating_sub(10);
            asked.drain(..extra);
        }
        let _ = self.state.save();
    }

    /// 新的对话要先说明现在的情况，接着说的就不用。
    fn first_words(&mut self, text: &str) -> String {
        let news = self.host.as_mut().map(|(_, h)| h.news()).unwrap_or_default();
        let news = if news.is_empty() {
            String::new()
        } else {
            format!("（应用刚才出了问题：\n{news}）\n\n")
        };
        if self.chat.is_some() {
            return format!("{news}{text}");
        }
        let running = self.running();
        let now = match &self.app {
            Some(app) => {
                let files: Vec<_> =
                    app.files().iter().map(|(p, n)| format!("{p}（{n} 字节）")).collect();
                let asked = self.state.apps.get(&app.name).map(|m| m.asked.as_slice());
                let asked = match asked {
                    None | Some([]) => String::new(),
                    Some(asked) => format!("\n以前提过的要求：\n- {}", asked.join("\n- ")),
                };
                format!(
                    "正在做的应用：{}，{}\n文件：{}{asked}",
                    app.name,
                    if running { "正在运行" } else { "没有运行" },
                    if files.is_empty() { "还没有".to_string() } else { files.join("、") },
                )
            }
            None => "还没有打开应用".to_string(),
        };
        let all = all();
        let all = if all.is_empty() { "还没有".to_string() } else { all.join("、") };
        format!("# 现在的情况\n\n{now}\n已有的应用：{all}\n\n# 用户说\n\n{news}{text}")
    }

    /// 执行这一轮的所有工具。写过文件就检查一遍，结果附在最后一个后面。
    async fn run_all(&mut self, talk: &mut Talk, calls: Vec<Call>) -> Result<Vec<Input>, Stopped> {
        let mut results = Vec::new();
        let mut wrote = None;
        let mut calls = calls.into_iter();
        let mut stopped = false;
        for call in calls.by_ref() {
            let done = self.run_one(talk, &call).await;
            let (text, failed) = match done {
                Ok(Ok(text)) => (text, false),
                Ok(Err(why)) => (why, true),
                Err(Stopped) => {
                    stopped = true;
                    ("用户按了停止".into(), true)
                }
            };
            if !failed && matches!(call.name.as_str(), "write_file" | "edit_file" | "delete_file") {
                wrote = Some(results.len());
            }
            results.push((call.id, cut(text), failed));
            if stopped {
                break;
            }
        }
        // 每个调用都要有结果，否则下一次接着说时接口不接受。
        results.extend(calls.map(|c| (c.id, "没有执行：用户按了停止".into(), true)));
        if let (Some(at), Some(app), false) = (wrote, &self.app, stopped) {
            talk.step("正在检查");
            match talk.or_stop(app.check()).await {
                Ok(Ok(warnings)) if warnings.is_empty() => {
                    results[at].1.push_str("\n检查通过，没有错误。");
                }
                Ok(Ok(warnings)) => {
                    results[at].1.push_str(&format!("\n检查通过，有警告：\n{warnings}"));
                }
                Ok(Err(why)) => results[at].1.push_str(&cut(format!("\n检查没有通过：\n{why}"))),
                Err(Stopped) => stopped = true,
            }
        }
        let results = results.into_iter().map(|(id, text, failed)| {
            let text = if text.is_empty() { "（空）".into() } else { text };
            Input::Result { id, text, failed }
        });
        let results = results.collect();
        if stopped {
            // 先记进对话，下次接着说时它知道做到了哪里。
            if let Some(chat) = &mut self.chat {
                chat.add(results);
            }
            return Err(Stopped);
        }
        Ok(results)
    }

    async fn run_one(&mut self, talk: &mut Talk, call: &Call) -> Result<Outcome, Stopped> {
        macro_rules! input {
            ($t:ty) => {
                match parse::<$t>(&call.input) {
                    Ok(v) => v,
                    Err(why) => return Ok(Err(why)),
                }
            };
        }
        macro_rules! app {
            () => {
                match &self.app {
                    Some(app) => app,
                    None => return Ok(Err("还没有打开应用，先用 open_app".into())),
                }
            };
        }
        Ok(match call.name.as_str() {
            "open_app" => {
                let i = input!(OpenApp);
                self.open(talk, i).await
            }
            "list_files" => {
                let _ = input!(Nothing);
                let files = app!().files();
                Ok(files.iter().map(|(p, n)| format!("{p}（{n} 字节）\n")).collect())
            }
            "read_file" => {
                let i = input!(PathOnly);
                app!().read(&i.path)
            }
            "write_file" => {
                let i = input!(WriteFile);
                app!().write(&i.path, &i.content).map(|()| format!("写好了 {}。", i.path))
            }
            "edit_file" => {
                let i = input!(EditFile);
                app!().edit(&i.path, &i.old, &i.new).map(|()| format!("改好了 {}。", i.path))
            }
            "delete_file" => {
                let i = input!(PathOnly);
                app!().delete(&i.path).map(|()| format!("删掉了 {}。", i.path))
            }
            "read_manual" => {
                let i = input!(ReadManual);
                let found = MANUALS.iter().find(|(name, _)| *name == i.name);
                found.map(|(_, text)| text.to_string()).ok_or_else(|| {
                    let names: Vec<_> = MANUALS.iter().map(|m| m.0).collect();
                    format!("没有这一本，有的是 {}", names.join("、"))
                })
            }
            "test" => {
                let _ = input!(Nothing);
                talk.step("正在测试");
                talk.or_stop(app!().test()).await?
            }
            "run" => {
                let i = input!(Run);
                return self.launch(talk, i).await;
            }
            "call_tool" => {
                let i = input!(CallTool);
                return self.call_tool(talk, i).await;
            }
            "app_log" => {
                let _ = input!(Nothing);
                match &mut self.host {
                    Some((_, host)) => {
                        let state = if host.is_running() { "正在运行" } else { "已经停了" };
                        Ok(format!("{state}\n{}{}", host.news(), host.log(100)))
                    }
                    None => Err("应用没有运行".into()),
                }
            }
            "ask_user" => {
                let i = input!(AskUser);
                let choices: Vec<_> = i.choices.iter().map(String::as_str).collect();
                let answer = talk.ask(&i.question, Vec::new(), &choices).await?;
                talk.step("正在做下一步");
                Ok(match answer {
                    Answer::Choice(n) => format!("用户选了：{}", choices[n]),
                    Answer::Text(text) => format!("用户说：{text}"),
                })
            }
            other => Err(format!("没有名叫 {other} 的工具")),
        })
    }

    async fn open(&mut self, talk: &mut Talk, i: OpenApp) -> Outcome {
        let app = if i.create { App::create(&i.name)? } else { App::open(&i.name)? };
        talk.step(format!("{} {}", if i.create { "新建应用" } else { "打开应用" }, i.name));
        let same = self.host.as_ref().is_some_and(|(name, _)| *name == i.name);
        if !same {
            // 一次只运行一个应用。
            self.close().await;
            self.pages.clear();
        }
        let files: String = app.files().iter().map(|(p, n)| format!("{p}（{n} 字节）\n")).collect();
        self.state.current = Some(i.name.clone());
        self.app = Some(app);
        self.remember();
        self.state.save()?;
        Ok(if i.create { format!("建好了 {}，还是空的。", i.name) } else { files })
    }

    /// 编译，问过用户以后启动或者换上新版本。
    async fn launch(&mut self, talk: &mut Talk, i: Run) -> Result<Outcome, Stopped> {
        let Some(app) = &self.app else {
            return Ok(Err("还没有打开应用，先用 open_app".into()));
        };
        let name = app.name.clone();
        talk.step("正在编译");
        let images = match talk.or_stop(app.build()).await? {
            Ok(images) => images,
            Err(why) => return Ok(Err(why)),
        };
        let permits = match self.permit(talk, &name, &images, &i).await? {
            Ok(permits) => permits,
            Err(why) => return Ok(Err(why)),
        };
        talk.step("正在启动");
        let same = self.running()
            && self.host.as_ref().is_some_and(|(n, h)| *n == name && h.permits == permits);
        let how = if same {
            let host = &mut self.host.as_mut().expect("正在运行").1;
            if let Err(why) = talk.or_stop(host.replace(&images)).await? {
                return Ok(Err(format!("没有换上新版本，旧版本还在运行：{why}")));
            }
            "换上了新版本，keep 里的数据留着。"
        } else {
            let had = self.host.is_some();
            self.close().await;
            self.pages.clear();
            match talk.or_stop(Host::start(&images, permits.clone())).await? {
                Ok(host) => self.host = Some((name, host)),
                Err(why) => return Ok(Err(why)),
            }
            if had {
                "重新启动了（权限有变化，或者原来的已经停了），以前的数据没有留下。"
            } else {
                "启动了。"
            }
        };
        self.pages = permits.listen.iter().filter_map(|l| page(l)).collect();
        let host = &mut self.host.as_mut().expect("刚启动").1;
        // 刚启动就出错的，过一会儿才看得到。
        talk.or_stop(sleep(Duration::from_millis(500))).await?;
        let news = host.news();
        let tools = talk.or_stop(host.tools()).await?.unwrap_or_default();
        let mut text = how.to_string();
        for page in &self.pages {
            text.push_str(&format!("\n网页：{page}（用户会看到打开的按钮）"));
        }
        if !news.is_empty() {
            text.push_str(&format!("\n出了问题：\n{news}{}", host.log(20)));
        }
        text.push_str(&format!("\n可以用 call_tool 调用的工具：\n{tools}"));
        Ok(Ok(text))
    }

    /// 应用要的权限，没同意过的逐个问用户。
    async fn permit(
        &mut self,
        talk: &mut Talk,
        name: &str,
        images: &[Image],
        i: &Run,
    ) -> Result<Result<Permits, String>, Stopped> {
        let mut permits = Permits::default();
        let nets: BTreeSet<_> = images.iter().flat_map(|i| &i.net).cloned().collect();
        let listens: BTreeSet<_> = images.iter().flat_map(|i| &i.listen).cloned().collect();
        for net in nets {
            let to = net.trim_end_matches(":443");
            let to = if to == "*" { "任何网站".to_string() } else { to.to_string() };
            let question = format!("这个应用要连接 {to}，可以吗？");
            if !self.allowed(talk, name, &format!("net {net}"), &question).await? {
                return Ok(Err(format!("用户不同意连接 {net}。不要再要这个权限，换个做法")));
            }
            permits.net.push(net);
        }
        for listen in listens {
            // 只给本机用的网页不用问。
            if page(&listen).is_none() {
                let question = format!(
                    "这个应用要在 {listen} 上接受别的电脑的连接，同一个网络里的人都能打开它，可以吗？"
                );
                if !self.allowed(talk, name, &format!("listen {listen}"), &question).await? {
                    return Ok(Err("用户不同意，改成只在 127.0.0.1 上监听".into()));
                }
            }
            permits.listen.push(listen);
        }
        for image in images {
            for key in &image.keys {
                let Some(want) = i.keys.iter().find(|k| k.name == *key) else {
                    return Ok(Err(format!(
                        "应用要用 key `{key}`：在 run 的 keys 里写明它的 name、host 和 why"
                    )));
                };
                let bound = match self.key(talk, want).await? {
                    Ok(bound) => bound,
                    Err(why) => return Ok(Err(why)),
                };
                let what = format!("key {}={key} {bound}", image.strand);
                let question = format!(
                    "这个应用要用你存的 key「{key}」，用来{}。它只会发给 {}，应用看不到内容。可以吗？",
                    want.why,
                    bound.trim_end_matches(":443"),
                );
                if !self.allowed(talk, name, &what, &question).await? {
                    return Ok(Err(format!("用户不同意用 key {key}")));
                }
                permits.keys.push((image.strand.clone(), key.clone()));
            }
        }
        for b in &i.background {
            permits.background.push((b.strand.clone(), b.tool.clone()));
        }
        Ok(Ok(permits))
    }

    async fn allowed(
        &mut self,
        talk: &mut Talk,
        name: &str,
        what: &str,
        question: &str,
    ) -> Result<bool, Stopped> {
        let memory = self.state.apps.entry(name.into()).or_default();
        if memory.allowed.iter().any(|a| a == what) {
            return Ok(true);
        }
        // 只认按钮。打字回答的当作不同意，话留给大模型看。
        let yes = match talk.ask(question, Vec::new(), &["可以", "不行"]).await? {
            Answer::Choice(n) => n == 0,
            Answer::Text(text) => {
                talk.extra.push(text);
                false
            }
        };
        talk.step("正在做下一步");
        if yes {
            memory.allowed.push(what.into());
            let _ = self.state.save();
        }
        Ok(yes)
    }

    /// 应用要用的 key 存了没有。没存就给用户一条命令，等他存好。返回它绑定的地址。
    async fn key(
        &mut self,
        talk: &mut Talk,
        want: &KeyWanted,
    ) -> Result<Result<String, String>, Stopped> {
        let to = match x_keys::check(&want.name, &want.host) {
            Ok(to) => to,
            Err(why) => return Ok(Err(why)),
        };
        loop {
            let found = x_keys::Keys::open(&group()).and_then(|k| k.get(&want.name));
            match found {
                Ok(Some((_, bound))) if bound == to => return Ok(Ok(bound)),
                Ok(Some((_, bound))) => {
                    return Ok(Err(format!(
                        "用户已经存了名叫 {} 的 key，但它只能发给 {bound}。换一个名字",
                        want.name
                    )))
                }
                Ok(None) => {}
                Err(why) => return Ok(Err(why)),
            }
            let line = format!(
                "& \"{}\" key set {} --to {}",
                process::tool("xhost").display(),
                want.name,
                want.host
            );
            let text = format!(
                "应用要用一个 key，用来{}，还没有存。在终端里运行下面这条命令，\
                 按提示粘贴 key，再回来按“存好了”。它只会发给 {}。\n\n{line}",
                want.why, want.host
            );
            let copy = vec![("复制命令".to_string(), Action::Copy(line))];
            match talk.ask(&text, copy, &["存好了", "先不用"]).await? {
                Answer::Choice(0) => talk.step("正在看 key 存好了没有"),
                Answer::Choice(_) => return Ok(Err("用户现在不想存这个 key".into())),
                Answer::Text(text) => {
                    return Ok(Err(format!("用户没有存 key，他说：{text}")));
                }
            }
        }
    }

    async fn call_tool(&mut self, talk: &mut Talk, i: CallTool) -> Result<Outcome, Stopped> {
        let Some((_, host)) = &mut self.host else {
            return Ok(Err("应用没有运行，先用 run".into()));
        };
        talk.step(format!("正在试用 {}", i.tool));
        let done = talk.or_stop(host.call(&i.strand, &i.tool, i.args)).await?;
        let (draft, value) = match done {
            Ok(done) => done,
            Err(why) => return Ok(Err(format!("{why}\n{}", host.news()))),
        };
        let Some(draft) = draft else {
            return Ok(Ok(value.to_string()));
        };
        // 应用自己规定了这件事要人同意，不能由大模型代替用户点头。
        let question = format!("应用准备做这件事，要你同意才会真的执行：\n{}", plain(&value));
        let answer = match talk.ask(&question, Vec::new(), &["同意", "不同意"]).await {
            Ok(answer) => answer,
            Err(stopped) => {
                let _ = host.decide(draft, false).await;
                return Err(stopped);
            }
        };
        let yes = matches!(answer, Answer::Choice(0));
        if let Answer::Text(text) = answer {
            talk.extra.push(text);
        }
        talk.step("正在做下一步");
        let done = talk.or_stop(host.decide(draft, yes)).await?;
        Ok(match done {
            Ok(value) if yes => Ok(format!("用户同意了，结果：{value}")),
            Ok(_) => Err("用户不同意，没有执行".into()),
            Err(why) => Err(why),
        })
    }
}

/// 监听的地址换成本机能打开的网页。别的电脑也能连的返回 `None`。
fn page(listen: &str) -> Option<String> {
    let local = ["127.0.0.1:", "localhost:", "[::1]:"].iter().any(|p| listen.starts_with(p));
    local.then(|| format!("http://{listen}/"))
}

/// 草稿写成给人看的样子：一行一项。
fn plain(value: &Value) -> String {
    match value {
        Value::Object(fields) => {
            fields.iter().map(|(k, v)| format!("{k}：{}\n", plain(v))).collect::<String>()
        }
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

fn cut(text: String) -> String {
    if text.chars().count() <= MAX_RESULT {
        return text;
    }
    let mut short: String = text.chars().take(MAX_RESULT).collect();
    short.push_str("\n（太长，后面的省略了）");
    short
}

/// 告诉用户怎样设置大模型。
fn show_setup(talk: &Talk, why: &str) {
    let tool = process::tool("xideset");
    let claude = format!("& \"{}\" claude", tool.display());
    let other = format!("& \"{}\" openai --url https://地址/v1 --model 模型名", tool.display());
    talk.say(Event::Say(format!(
        "{why}在终端（PowerShell）里运行下面其中一条命令，按提示粘贴 key，再回来按回车。\n\n\
         用 Claude：\n{claude}\n\n用 OpenAI 兼容的服务，把地址和模型名换成你的：\n{other}"
    )));
    talk.say(Event::Buttons(vec![
        ("复制 Claude 的命令".into(), Action::Copy(claude)),
        ("复制另一条命令".into(), Action::Copy(other)),
    ]));
}

/// 大模型正在写的东西换成一行进度。
#[derive(Default)]
struct Progress {
    /// 它说的正在做什么，可能分几段到。
    note: String,
    tool: String,
    args: String,
    shown: String,
}

impl Progress {
    fn see(&mut self, d: Delta) -> Option<Event> {
        match d {
            Delta::Note(more) => {
                let first = self.note.is_empty();
                self.note.push_str(&more);
                let text = self.note.trim().to_string();
                return match (text.is_empty(), first) {
                    (true, _) => None,
                    (_, true) => Some(Event::Step(text)),
                    _ => Some(Event::Progress(text)),
                };
            }
            Delta::Call(name) => {
                self.note.clear();
                self.tool = name;
                self.args.clear();
                self.shown.clear();
                return None;
            }
            Delta::Args(more) => self.args.push_str(&more),
        }
        if !matches!(self.tool.as_str(), "write_file" | "edit_file") {
            return None;
        }
        // path 是第一个参数，写内容以前就到了。
        let rest = self.args.split_once("\"path\"")?.1.split_once('"')?.1;
        let (path, rest) = rest.split_once('"')?;
        // 每十行报一次，不闪来闪去。
        let lines = rest.matches("\\n").count() / 10 * 10;
        let first = self.shown.is_empty();
        let text = match lines {
            0 => format!("正在写 {path}"),
            n => format!("正在写 {path}，{n} 行"),
        };
        if text == self.shown {
            return None;
        }
        self.shown = text.clone();
        Some(if first { Event::Step(text) } else { Event::Progress(text) })
    }
}

fn system() -> String {
    // 开头的 `---` 之间是给别的 agent 找手册用的，这里不需要。
    let skill = SKILL.splitn(3, "---").nth(2).unwrap_or(SKILL);
    format!("{}{}", include_str!("prompt.md"), skill.trim_start())
}

fn parse<T: DeserializeOwned>(input: &Value) -> Result<T, String> {
    // SDK 解不开参数时放在这个字段里，原文要还给大模型看。
    if input.is_string() || input.get("INVALID_JSON").is_some() {
        return Err(format!("参数不是完整的 JSON，再写一次：{input}"));
    }
    serde_json::from_value(input.clone()).map_err(|e| format!("参数不对：{e}"))
}

macro_rules! inputs {
    ($($(#[$m:meta])* $name:ident { $($(#[$f:meta])* $field:ident: $t:ty),* $(,)? })*) => {
        $(
            $(#[$m])*
            #[derive(Deserialize)]
            #[serde(deny_unknown_fields)]
            struct $name { $($(#[$f])* $field: $t),* }
        )*
    };
}

inputs! {
    Nothing {}
    OpenApp { name: String, #[serde(default)] create: bool }
    PathOnly { path: String }
    WriteFile { path: String, content: String }
    EditFile { path: String, old: String, new: String }
    ReadManual { name: String }
    KeyWanted { name: String, host: String, why: String }
    Background { strand: String, tool: String }
    Run { #[serde(default)] keys: Vec<KeyWanted>, #[serde(default)] background: Vec<Background> }
    CallTool { strand: String, tool: String, #[serde(default = "no_args")] args: Value }
    AskUser { question: String, choices: Vec<String> }
}

fn no_args() -> Value {
    json!({})
}

fn tools() -> Vec<Tool> {
    let object = |properties: Value, required: &[&str]| {
        json!({
            "type": "object", "properties": properties,
            "required": required, "additionalProperties": false,
        })
    };
    let text = |about: &str| json!({"type": "string", "description": about});
    let path = || text("相对于应用目录的路径，例如 todo.x、web/page.x、x.pack");
    let manuals: Vec<_> = MANUALS.iter().map(|m| m.0).collect();
    let tool = |name, about, input| Tool { name, about, input };
    vec![
        tool(
            "open_app",
            "打开一个应用，之后的工具都对它起作用。返回它有哪些文件。",
            object(
                json!({
                    "name": text("应用的名字，也是包名：小写字母、数字、下划线，例如 todo"),
                    "create": {"type": "boolean", "description": "新建时写 true"},
                }),
                &["name"],
            ),
        ),
        tool("list_files", "列出应用的源文件。", object(json!({}), &[])),
        tool("read_file", "读一个源文件的全文。", object(json!({"path": path()}), &["path"])),
        tool(
            "write_file",
            "写一个源文件的全文，没有就新建，有就换掉。只能写 x.pack 和 .x、.md、.txt、.json。\
             这一轮的文件都写完以后自动检查，诊断附在结果里。",
            object(
                json!({"path": path(), "content": text("文件的全文")}),
                &["path", "content"],
            ),
        ),
        tool(
            "edit_file",
            "改源文件里的一处：把 old 换成 new。old 要和文件里的一字不差，而且只出现一次。改完自动检查。",
            object(
                json!({"path": path(), "old": text("原来的文字"), "new": text("新的文字")}),
                &["path", "old", "new"],
            ),
        ),
        tool("delete_file", "删掉一个源文件。", object(json!({"path": path()}), &["path"])),
        tool(
            "read_manual",
            "读 X 手册的一本：apps 从头搭应用，network 联网、JSON、大模型和网页服务，stdlib 标准库，\
             strands 线、并发和状态，testing 测试，diagnostics 诊断怎么改。",
            object(json!({"name": {"type": "string", "enum": manuals}}), &["name"]),
        ),
        tool("test", "运行应用的所有测试。", object(json!({}), &[])),
        tool(
            "run",
            "编译应用并启动；已经在运行的换成新版本。应用要联网、用 key 时由 IDE 问用户，不用你先问。\
             返回网页的地址和可以调用的工具。",
            object(
                json!({
                    "keys": {
                        "type": "array",
                        "description": "x.pack 里每个 allow key 写一项",
                        "items": object(
                            json!({
                                "name": text("x.pack 里写的名字"),
                                "host": text("这个 key 发给哪里，例如 api.openai.com"),
                                "why": text("用来做什么，接在“用来”后面给用户看，例如 查天气"),
                            }),
                            &["name", "host", "why"],
                        ),
                    },
                    "background": {
                        "type": "array",
                        "description": "要一直运行的工具，例如定时检查的循环",
                        "items": object(
                            json!({
                                "strand": text("线的全名，例如 reminder.Reminders"),
                                "tool": text("工具名，例如 serve"),
                            }),
                            &["strand", "tool"],
                        ),
                    },
                }),
                &[],
            ),
        ),
        tool(
            "call_tool",
            "调用正在运行的应用的一个工具，会真的执行。用来试功能，或者替用户操作应用。",
            object(
                json!({
                    "strand": text("线的全名，例如 todo.Todo"),
                    "tool": text("工具名"),
                    "args": {"type": "object", "description": "参数，按工具说明写"},
                }),
                &["strand", "tool"],
            ),
        ),
        tool("app_log", "看应用是不是还在运行，以及最近的日志。", object(json!({}), &[])),
        tool(
            "ask_user",
            "问用户一个问题，等他选一个或者自己打字回答。只在选错了要大改时用。",
            object(
                json!({
                    "question": text("问题，用平常的话，不超过两句"),
                    "choices": {
                        "type": "array", "items": {"type": "string"}, "minItems": 2, "maxItems": 4,
                        "description": "可以选的答案，每个不超过十个字，推荐的放第一个",
                    },
                }),
                &["question", "choices"],
            ),
        ),
    ]
}

/// 后台的主循环：一直等用户说话，窗口关了才结束。
pub async fn serve(mut talk: Talk) {
    let mut agent = Agent::default();
    while let Some(command) = talk.hear().await {
        match command {
            Command::Submit(text) => agent.handle(&mut talk, text).await,
            Command::Mic => crate::voice::listen(&mut talk).await,
            Command::Stop | Command::Answer(..) => {}
        }
    }
    agent.close().await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_shows_the_file() {
        let mut p = Progress::default();
        assert_eq!(p.see(Delta::Note("先看".into())), Some(Event::Step("先看".into())));
        assert_eq!(p.see(Delta::Note("源码".into())), Some(Event::Progress("先看源码".into())));
        assert_eq!(p.see(Delta::Call("write_file".into())), None);
        assert_eq!(p.see(Delta::Args("{\"pa".into())), None);
        let step = p.see(Delta::Args("th\": \"todo.x\", \"content\": \"".into()));
        assert_eq!(step, Some(Event::Step("正在写 todo.x".into())));
        assert_eq!(p.see(Delta::Args("a\\nb".into())), None);
        let more = p.see(Delta::Args("\\n".repeat(12)));
        assert_eq!(more, Some(Event::Progress("正在写 todo.x，10 行".into())));
    }

    #[test]
    fn inputs_are_checked() {
        assert!(parse::<WriteFile>(&json!({"path": "a.x"})).is_err());
        assert!(parse::<WriteFile>(&json!({"path": "a.x", "content": "", "more": 1})).is_err());
        assert!(parse::<Nothing>(&json!({"INVALID_JSON": "{\"a"})).is_err());
        assert!(parse::<Run>(&json!({})).is_ok());
    }

    #[test]
    fn only_local_pages_open() {
        assert_eq!(page("127.0.0.1:8700").as_deref(), Some("http://127.0.0.1:8700/"));
        assert_eq!(page(":8700"), None);
        assert_eq!(page("0.0.0.0:8700"), None);
        assert_eq!(page("127.0.0.1.evil.com:80"), None);
    }

    #[test]
    fn manual_has_no_front_matter() {
        let s = system();
        assert!(!s.contains("description:"));
        assert!(s.contains("# 写 X 代码"));
    }
}
