//! 智能体：把用户的话交给大模型，执行它要的工具，直到做完。
//!
//! IDE 和每个做出来的应用里是同一个智能体。区别只有一处：在应用里，它改的是自己，
//! 做好以后换到正在用的窗口上；在 IDE 里，做好以后打开应用，IDE 关掉自己。

mod chats;
mod connect;
mod hands;
mod helper;
mod progress;
mod shell;
mod slash;
mod talk;
mod tools;
mod trial;

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use futures_util::stream::{FuturesUnordered, StreamExt};
use serde_json::{json, Value};
use tokio::{
    sync::{mpsc::UnboundedReceiver, watch, Notify},
    time::{sleep, timeout},
};

pub use talk::{Stopped, Talk};

use crate::{
    apps::{all, find_exe, shelf, App, Memory, Notes, State},
    clock,
    computer::{self, Content, Granted, Grants},
    host::Line,
    model::{Call, Chat, Delta, Failure, Input, Stop},
    payload::Package,
    folders::{self, Given, Grant},
    screen::{Asked, Pages, Wanted, What, Which},
    settings::{Service, Settings},
    setup, skills,
    timers::{Timer, Timers},
    ui::{Action, Command, Event, Mode},
};
use connect::Servers;
use hands::{file_list, Codes, Hands, WRITES};
use progress::Progress;
use shell::Jobs;
use talk::Answer;
use tools::*;
use trial::{Live, Trial};

/// 一次要求最多来回多少轮，防止没完没了地花钱。
const MAX_TURNS: usize = 200;
/// 对话长到这么多就压缩：让它写一份交接，用交接开始新的对话。
const MAX_TOKENS: i64 = 200_000;
/// 工具的结果最多给大模型看多少字。
const MAX_RESULT: usize = 40_000;

const SKILL: &str = include_str!("../../../skills/x-lang/SKILL.md");

type Outcome = Result<String, String>;

/// 界面要调用的工具往哪个宿主发。
#[derive(Clone, Default)]
struct Lines {
    /// 没有写的是正在启动，写着 `None` 的是没有运行。
    all: Arc<watch::Sender<HashMap<Which, Option<Line>>>>,
    broken: Arc<Notify>,
}

impl Lines {
    fn set(&self, which: Which, line: Option<Line>) {
        self.all.send_modify(|all| {
            all.insert(which, line);
        });
    }

    /// 马上就要启动，界面这时候的调用先等着。
    fn starting(&self, which: Which) {
        self.all.send_modify(|all| {
            all.remove(&which);
        });
    }

    async fn get(&self, which: Which) -> Option<Line> {
        let mut all = self.all.subscribe();
        let ready = all.wait_for(|all| all.contains_key(&which));
        let ready = timeout(Duration::from_secs(60), ready).await.ok()?.ok()?;
        ready.get(&which).cloned().flatten()
    }
}

/// 改过以后做到了哪一步，交付时要都做过。
#[derive(Default)]
struct Steps {
    /// 改过，还没有交付。
    changed: bool,
    tested: bool,
    ran: bool,
    looked: bool,
    tried: bool,
}

pub struct Agent {
    chat: Option<Chat>,
    /// 这次对话里说明过现在的情况没有。
    told: bool,
    /// 对话是从磁盘上接着的，还没有成功说过一轮。
    resumed: bool,
    /// 对话太长时它自己写的交接，新的对话从这里接着做。
    handover: String,
    /// 下一次说话时顺便告诉它的事。
    aside: Vec<String>,
    /// 只做计划，用户点头以前不动手。
    planning: bool,
    /// 用户说过放手做：这次对话里不一件件问，有危险的照样问。
    free: bool,
    /// 帮手也一起用。
    code: Codes,
    jobs: Jobs,
    servers: Servers,
    /// 用户附上的，不用再问能不能看。
    given: Vec<PathBuf>,
    /// 这次要求里已经存过改之前的样子。
    kept: bool,
    /// 刚才的工具改了源码。
    touched: bool,
    /// 一共发了几次、用了多少，给 `/用量` 看。
    spent: (u32, i64),
    timers: Timers,
    /// 这次对话用的模型。用户换了模型就换一个新的对话。
    using: Option<Service>,
    tokens: i64,
    app: Option<App>,
    memory: Memory,
    /// 用户现在说的这句。
    asking: String,
    pages: Pages,
    lines: Lines,
    trial: Option<Trial>,
    /// 用户正在用的那一份。只有在应用里才有。
    live: Option<Live>,
    steps: Steps,
    plan: Vec<PlanStep>,
    /// 交付时要对用户说的话，说完这一轮就结束。
    delivered: Option<String>,
    /// 应用已经打开，IDE 该关掉自己了。
    leave: bool,
    /// 这个模型不会看图。
    blind: bool,
    /// 给大模型看的图，跟在这一轮工具的结果后面。
    pictures: Vec<Input>,
}

impl Agent {
    fn new(pages: Pages, lines: Lines) -> Self {
        Self {
            chat: None,
            told: false,
            resumed: false,
            handover: String::new(),
            aside: Vec::new(),
            planning: false,
            free: false,
            code: Codes::default(),
            jobs: Jobs::default(),
            servers: Servers::default(),
            given: Vec::new(),
            kept: false,
            touched: false,
            spent: (0, 0),
            timers: Timers::load(chats::IDE),
            using: None,
            tokens: 0,
            app: None,
            memory: Memory::default(),
            asking: String::new(),
            pages,
            lines,
            trial: None,
            live: None,
            steps: Steps::default(),
            plan: Vec::new(),
            delivered: None,
            leave: false,
            blind: false,
            pictures: Vec::new(),
        }
    }

    /// 对话和定时记在谁的名下：应用里是应用自己，IDE 里是 IDE。
    fn owner(&self) -> &str {
        self.live.as_ref().map_or(chats::IDE, |l| &l.about.name)
    }

    fn hands(&self) -> Hands {
        Hands {
            app: self.app.clone(),
            pages: self.pages.clone(),
            given: self.given.clone(),
            free: self.free,
            code: self.code.clone(),
        }
    }

    fn service(&self) -> &Service {
        self.using.as_ref().expect("调用前检查过")
    }

    /// 换一个新的对话。
    fn restart(&mut self) {
        self.chat = None;
        self.told = false;
        self.resumed = false;
        self.tokens = 0;
    }

    fn take_app(&mut self, app: App) {
        self.memory = Memory::load(&app.name);
        self.app = Some(app);
        self.steps = Steps::default();
    }

    /// 处理用户的一句话，做完才返回。
    async fn handle(&mut self, talk: &mut Talk, text: String) {
        talk.say(Event::Mode(Mode::Working));
        talk.step("正在想");
        talk.extra.clear();
        let service = match Settings::load().map(|s| s.chat()) {
            Ok(Some(service)) => service,
            other => {
                // 刚打的字还给用户，设置好以后直接按回车就行。
                talk.say(Event::Input(text));
                talk.say(Event::Mode(Mode::Idle));
                show_setup(talk, &other.err().map_or("还没有设置大模型。".into(), |why| format!("{why}。")));
                return;
            }
        };
        self.use_service(service);
        self.plan.clear();
        self.delivered = None;
        self.kept = false;
        self.asking = text.clone();
        // 应用刚打开，或者关掉又打开：接着上次的对话。
        let new = self.chat.is_none() && !self.told && self.handover.is_empty();
        if new && self.live.is_some() {
            self.resume(self.owner().to_string().as_str(), false);
        }
        let end = self.work(talk, &text).await;
        self.planning = false;
        talk.say(Event::Mode(Mode::Idle));
        talk.say(Event::Plan(String::new()));
        let said = match end {
            Ok(Ok(said)) => said,
            Ok(Err(failure)) => {
                // 连不上不怪对话，下次接着说。别的错接着用多半还是错，下次重新开始。
                if !failure.again && !failure.key {
                    self.restart();
                    chats::forget(self.owner());
                }
                if failure.key {
                    talk.say(Event::Input(text));
                    show_setup(talk, &format!("{}。", failure.why));
                    return;
                }
                format!("没有做完：{}。写好的部分都留着，可以接着说。", failure.why)
            }
            Err(Stopped) => "已经停下。写好的部分都留着。".into(),
        };
        self.keep_chat();
        if self.leave {
            // 要说的话由刚打开的应用来说，打开以前已经记下。
            talk.say(Event::Quit);
            return;
        }
        self.remember(&said);
        talk.say(Event::Say(said));
        talk.say(Event::Buttons(self.buttons()));
    }

    /// 每次用的时候再读设置：用户可能刚在设置里改过。换了模型就换一个新的对话。
    fn use_service(&mut self, service: Service) {
        if self.using.as_ref() != Some(&service) {
            if self.using.is_some() {
                self.restart();
            }
            self.blind = false;
            self.using = Some(service);
        }
    }

    /// 接着存下来的对话说。返回用户上次最后说的那句。
    fn resume(&mut self, owner: &str, any: bool) -> Option<String> {
        let (service, system, tools) = (self.service().clone(), system(), tools());
        let mut chat = Chat::new(&service, &system, &tools).ok()?;
        let (tokens, asked) = chats::restore(owner, &mut chat, (&service, &system, &tools), any)?;
        self.chat = Some(chat);
        self.tokens = tokens;
        self.told = false;
        self.resumed = true;
        Some(asked)
    }

    /// 存下对话。刚做好的应用也存一份，它里面的智能体从这里接着说。
    fn keep_chat(&self) {
        let (Some(chat), Some(service)) = (&self.chat, &self.using) else { return };
        let (system, tools) = (system(), tools());
        let mut owners = vec![self.owner()];
        if let (true, Some(app)) = (self.leave, &self.app) {
            owners.push(&app.name);
        }
        for owner in owners {
            chats::save(owner, chat, (service, &system, &tools), self.tokens, &self.asking);
        }
    }

    fn buttons(&self) -> Vec<(String, Action)> {
        let Some(app) = &self.app else { return Vec::new() };
        let mut list = Vec::new();
        let mine = self.live.as_ref().is_some_and(|l| l.about.name == app.name);
        if mine && self.delivered.is_some() && app.versions().len() > 1 {
            list.push(("退回上一版".to_string(), Action::Back));
        }
        if let (false, Some(exe)) = (mine, self.exe()) {
            list.push(("打开软件".to_string(), Action::Reveal(exe)));
        }
        list.push(("打开代码文件夹".to_string(), Action::Reveal(app.root().into())));
        list
    }

    /// 正在做的应用的 exe，做好过才有。
    fn exe(&self) -> Option<PathBuf> {
        let app = self.app.as_ref()?;
        if let Some(live) = self.live.as_ref().filter(|l| l.about.name == app.name) {
            return Some(live.exe.clone());
        }
        find_exe(&app.name)
    }

    fn remember(&mut self, said: &str) {
        if let Some(app) = &self.app {
            self.memory.add(&self.asking, said);
            let _ = self.memory.save(&app.name);
        }
    }

    async fn work(
        &mut self,
        talk: &mut Talk,
        text: &str,
    ) -> Result<Result<String, Failure>, Stopped> {
        let mut input = vec![Input::User(self.first_words(text))];
        input.extend(attach(&mut self.given, std::mem::take(&mut talk.files)));
        let (mut tries, mut too_long, mut pushed) = (0, 0, 0);
        for _ in 0..MAX_TURNS {
            if self.tokens > MAX_TOKENS && self.chat.is_some() {
                self.shorten(talk, input).await?;
                let start = self.first_words(text);
                input = vec![Input::User(format!("{start}\n\n接着做，不要从头再来。"))];
            }
            let chat = match &mut self.chat {
                Some(chat) => chat,
                None => {
                    let service = self.using.as_ref().expect("调用前检查过");
                    match Chat::new(service, &system(), &tools()) {
                        Ok(chat) => self.chat.insert(chat),
                        Err(failure) => return Ok(Err(failure)),
                    }
                }
            };
            input.extend(talk.extra.drain(..).map(Input::User));
            if !talk.files.is_empty() {
                input.extend(attach(&mut self.given, std::mem::take(&mut talk.files)));
            }
            if !input.is_empty() {
                chat.add(std::mem::take(&mut input));
            }
            let reply = match turn(chat, talk).await? {
                Ok(reply) => reply,
                Err(failure) if failure.again && tries < 4 => {
                    let wait = [2, 5, 15, 30][tries];
                    tries += 1;
                    talk.step(format!("{}。{wait} 秒后再试", failure.why));
                    talk.or_stop(sleep(Duration::from_secs(wait))).await?;
                    continue;
                }
                // 不会看图的模型收到图会报错，换成文字再试一次。
                Err(failure) if !failure.key && !self.blind && chat.drop_pictures() => {
                    self.blind = true;
                    talk.step(failure.why);
                    continue;
                }
                // 存下来的对话接不上了，用交接的办法重新开始。
                Err(failure) if self.resumed && !failure.again && !failure.key => {
                    self.restart();
                    input = vec![Input::User(self.first_words(text))];
                    continue;
                }
                Err(failure) => return Ok(Err(failure)),
            };
            tries = 0;
            self.resumed = false;
            self.tokens = reply.tokens;
            self.spent = (self.spent.0 + 1, self.spent.1 + reply.tokens);
            match reply.stop {
                Stop::Done if talk.extra.is_empty() => {
                    // 改了却没有交付，用户看到的还是旧的。提醒它做完，提醒两次还不做就算了。
                    if self.steps.changed && pushed < 2 {
                        pushed += 1;
                        let text = "你改了源码，但是还没有交付，用户用不到。接着做完：测试、run、look、\
                                    try_ui，再用 deliver 交付。实在做不成，就说清楚卡在哪里。";
                        input.push(Input::User(text.into()));
                        continue;
                    }
                    let said = reply.text.trim();
                    return Ok(Ok(if said.is_empty() { "做完了。" } else { said }.to_string()));
                }
                // 说完了，但是用户又补充了要求，接着做。
                Stop::Done | Stop::Pause => {}
                Stop::Tools => {
                    talk.step("正在做下一步");
                    input = self.run_all(talk, reply.calls).await?;
                    input.extend(self.jobs.news().into_iter().map(|n| Input::User(format!("（{n}）"))));
                    if let (Some(said), true) = (&self.delivered, talk.extra.is_empty()) {
                        let said = said.clone();
                        if let Some(chat) = &mut self.chat {
                            chat.add(input);
                        }
                        return Ok(Ok(said));
                    }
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
                    return Ok(Err(Failure::new(format!("大模型意外停下（{why}），再试一次"))))
                }
            }
        }
        Ok(Err(Failure::new("来回太多次还没做好。可以把要求拆小一点，再说一次")))
    }

    /// 对话快装不下了：让它写一份交接，下次换一个新的对话接着做。
    async fn shorten(&mut self, talk: &mut Talk, mut input: Vec<Input>) -> Result<(), Stopped> {
        talk.step("正在整理对话");
        let ask = "对话快装不下了，马上换一个新的对话接着做。现在不要调用工具，只写一份交接：\
                   用户要什么，已经做好什么，定下了哪些做法和原因，试过哪些不行，接下来一步一步做什么。\
                   源码在磁盘上，不用抄。";
        input.push(Input::User(ask.into()));
        let chat = self.chat.as_mut().expect("调用前检查过");
        chat.add(input);
        let reply = turn(chat, talk).await?;
        self.restart();
        // 写不出交接也能接着做，源码和要求都还在。
        self.handover = reply.map(|r| r.text).unwrap_or_default();
        Ok(())
    }

    /// 新的对话要先说明现在的情况，接着说的就不用。
    fn first_words(&mut self, text: &str) -> String {
        let mut news: Vec<String> = self.aside.drain(..).collect();
        news.extend(self.jobs.news());
        if let Some(live) = &mut self.live {
            let said = live.news();
            if !said.is_empty() {
                news.push(format!("用户正在用的软件刚才出了问题：\n{said}"));
            }
        }
        let problems = self.pages.problems(Which::App);
        if !problems.is_empty() {
            news.push(format!("用户正在用的界面有脚本错误：\n{}", problems.join("\n")));
        }
        if self.planning {
            news.push("用户要先看计划：先看资料、想清楚，用 propose_plan 给他看，他点头以前不要动手。".into());
        }
        let news: String = news.iter().map(|n| format!("（{n}）\n\n")).collect();
        if self.told {
            return format!("{news}{text}");
        }
        self.told = true;
        let mut now = self.situation();
        if self.resumed {
            now = format!("（这是接着上次的对话，中间可能隔了很久。下面是现在的情况，以它为准。）\n\n{now}");
        }
        if !self.handover.is_empty() {
            let notes = std::mem::take(&mut self.handover);
            now.push_str(&format!("\n# 前面做到哪里（你自己写的交接）\n\n{notes}\n"));
        }
        format!("# 现在的情况\n\n{now}\n# 用户说\n\n{news}{text}")
    }

    fn situation(&self) -> String {
        let mut now = format!("现在是 {}。\n", clock::say(clock::now()));
        match &self.live {
            Some(live) => now.push_str(&format!(
                "你就在软件“{}”（{}）里面，用户正开着它。用户说的改动多半是要改它，改好以后用 deliver \
                 换到正在用的窗口上。现在是第 {} 版。\n",
                live.about.look.title, live.about.name, live.about.version
            )),
            None => now.push_str(
                "你在 IDE 里。做好以后用 deliver 打开做好的软件，IDE 会关掉自己，以后由软件里的你接着改。\n",
            ),
        }
        match &self.app {
            Some(app) => {
                let files: Vec<_> =
                    app.files().iter().map(|(p, n)| format!("{p}（{n} 字节）")).collect();
                now.push_str(&format!(
                    "正在做的应用：{}\n代码在：{}\n",
                    app.name,
                    app.root().display()
                ));
                if let Some(exe) = self.exe() {
                    now.push_str(&format!("做好的软件：{}\n", exe.display()));
                }
                let files = if files.is_empty() { "还没有".into() } else { files.join("、") };
                now.push_str(&format!("文件：{files}\n"));
                let given = folders::load(&app.name);
                if !given.is_empty() {
                    now.push_str("用户在这个软件里选过的文件夹和程序：\n");
                    now.extend(given.iter().map(|g| format!("- {g}\n")));
                }
                if !files.contains("ui/index.html") && !files.starts_with("还没有") {
                    now.push_str("它还没有 ui/ 界面，是旧的做法。要改它时，先改成有自己窗口的软件。\n");
                }
                if let Ok(notes) = app.read("NOTES.md") {
                    now.push_str(&format!("NOTES.md，你以前写的关于这个应用的说明：\n{}\n", cut(notes)));
                }
                let history = &self.memory.history;
                if !history.is_empty() {
                    now.push_str("以前的要求和结果，从旧到新：\n");
                    for past in &history[history.len().saturating_sub(12)..] {
                        now.push_str(&format!("- 用户：{}\n  你：{}\n", past.asked, past.said));
                    }
                }
            }
            None => now.push_str("还没有打开应用。\n"),
        }
        let all = all();
        let all = if all.is_empty() { "还没有".to_string() } else { all.join("、") };
        now.push_str(&format!("所有应用：{all}\n做好的软件都放在：{}\n", shelf().display()));
        let skills = skills::all();
        if !skills.is_empty() {
            now.push_str("有这些技能，对得上时先用 use_skill 读：\n");
            now.extend(skills.iter().map(|s| format!("- {}：{}\n", s.name, s.about)));
        }
        let tools = crate::connect::names();
        if !tools.is_empty() {
            now.push_str(&format!("接着这些外面的工具，要用时先用 connectors 看：{}\n", tools.join("、")));
        }
        if !self.timers.is_empty() {
            now.push_str(&format!("定好的时：\n{}\n", self.timers.show()));
        }
        let notes = Notes::load();
        if !notes.trim().is_empty() {
            now.push_str(&format!("你记着的关于用户的事：\n{notes}\n"));
        }
        now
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
            if std::mem::take(&mut self.touched) {
                wrote = Some(results.len());
                self.steps = Steps { changed: true, ..Steps::default() };
            }
            results.push((call.id, cut(text), failed));
            if stopped || self.delivered.is_some() {
                break;
            }
        }
        // 每个调用都要有结果，否则下一次接着说时接口不接受。
        results.extend(calls.map(|c| (c.id, "没有执行：这一轮已经结束".into(), true)));
        if let (Some(at), Some(app), false) = (wrote, &self.app, stopped) {
            talk.step("正在检查");
            match talk.or_stop(app.check()).await {
                Ok(found) => results[at].1.push_str(&cut(format!("\n{found}"))),
                Err(Stopped) => stopped = true,
            }
        }
        let results = results.into_iter().map(|(id, text, failed)| {
            let text = if text.is_empty() { "（空）".into() } else { text };
            Input::Result { id, text, failed }
        });
        let mut results: Vec<_> = results.collect();
        results.append(&mut self.pictures);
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
        macro_rules! ok {
            ($e:expr) => {
                match $e {
                    Ok(v) => v,
                    Err(why) => return Ok(Err(why)),
                }
            };
        }
        let name = call.name.as_str();
        if self.planning && ACTS.contains(&name) {
            return Ok(Err("用户要先看计划。先用 propose_plan 给他看，他点头以后再动手".into()));
        }
        if WRITES.contains(&name) || name == "restore_version" {
            ok!(self.before_change());
        }
        // 先问好能不能看，再去看。
        if ["list_folder", "read_computer_file", "search_folder"].contains(&name) {
            let path = call.input["path"].as_str().unwrap_or_default();
            ok!(self.reach(talk, path, false).await?);
        }
        match name {
            "search_web" => {
                talk.step(format!("正在网上找：{}", call.input["words"].as_str().unwrap_or("")));
            }
            "read_web" => talk.step("正在看网页"),
            "search_folder" => talk.step("正在找文件"),
            _ => {}
        }
        let hands = self.hands();
        if let Some(done) = talk.or_stop(hands.use_tool(name, &call.input)).await? {
            let mut seen = ok!(done);
            self.touched = WRITES.contains(&name);
            self.pictures.append(&mut seen.pictures);
            return Ok(Ok(seen.text));
        }
        Ok(match call.name.as_str() {
            "plan" => {
                self.plan = input!(Plan).steps;
                talk.say(Event::Plan(plan_text(&self.plan)));
                Ok("用户看到了。".into())
            }
            "open_app" => {
                let i = input!(OpenApp);
                self.open(talk, i).await
            }
            "test" => {
                let _ = input!(Nothing);
                talk.step("正在测试");
                let done = talk.or_stop(app!().test()).await?;
                self.steps.tested = done.is_ok();
                done
            }
            "run" => {
                let i = input!(Run);
                return self.launch(talk, i).await;
            }
            "look" => {
                let i = input!(LookAt);
                return self.look(talk, i).await;
            }
            "try_ui" => {
                let i = input!(TryUi);
                return self.try_ui(talk, &i.code).await;
            }
            "call_tool" => {
                let i = input!(CallTool);
                return self.call_tool(talk, i).await;
            }
            "app_log" => {
                let _ = input!(Nothing);
                self.log()
            }
            "deliver" => {
                let i = input!(Deliver);
                return self.deliver(talk, i).await;
            }
            "versions" => {
                let _ = input!(Nothing);
                let all = app!().versions();
                Ok(if all.is_empty() { "还没有交付过".into() } else { format!("交付过这几版：{all:?}") })
            }
            "restore_version" => {
                let i = input!(Restore);
                ok!(app!().restore(i.version));
                self.touched = true;
                Ok(format!("源码换成了第 {} 版。", i.version))
            }
            "remember" => {
                let i = input!(Remember);
                Notes::change(i.add.as_deref(), i.remove.as_deref())
            }
            "propose_plan" => {
                let i = input!(ProposePlan);
                let answer = talk.ask(&i.text, Vec::new(), &["照这个做", "不做了"]).await?;
                talk.step("正在做下一步");
                match answer {
                    Answer::Choice(0) => {
                        self.planning = false;
                        Ok("用户同意了，照着做。".into())
                    }
                    Answer::Choice(_) => Err("用户不想做了。不要动手，回一句就结束".into()),
                    Answer::Text(text) => {
                        self.planning = true;
                        Ok(format!("用户说：{text}\n照他说的改好计划，再用 propose_plan 给他看。"))
                    }
                }
            }
            "helpers" => {
                let i = input!(Helpers);
                return self.helpers(talk, i).await;
            }
            "save_skill" => {
                let i = input!(SaveSkill);
                skills::save(&i.name, &i.about, &i.text)
                    .map(|()| format!("存好了，用户打 /{} 也能直接用。", i.name))
            }
            "schedule" => {
                let i = input!(Schedule);
                match (i.action.as_str(), i.id) {
                    ("add", None) => {
                        let task = i.task.unwrap_or_default();
                        self.timers
                            .add(&task, i.after_minutes, i.every_minutes, i.daily_at.as_deref())
                            .map(|line| format!("定好了：{line}\n告诉用户：软件开着时才会做。"))
                    }
                    ("list", None) if self.timers.is_empty() => Ok("还没有定时。".into()),
                    ("list", None) => Ok(self.timers.show()),
                    ("remove", Some(id)) => self.timers.remove(id).map(|()| "去掉了。".into()),
                    _ => Err("action 是 add、list 或者 remove，remove 要写 id".into()),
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
            "change_file" => {
                let i = input!(ChangeFile);
                let path = ok!(self.reach(talk, &i.path, true).await?);
                match (i.action.as_str(), i.content, i.to) {
                    ("write", Some(text), None) => computer::write(&path, &text),
                    ("folder", None, None) => computer::make_folder(&path),
                    ("bin", None, None) => computer::to_bin(&path),
                    ("move", None, Some(to)) => {
                        let to = ok!(self.reach(talk, &to, true).await?);
                        computer::rename(&path, &to)
                    }
                    _ => Err("write 要写 content，move 要写 to，folder 和 bin 只写 path".into()),
                }
                .map(|()| "做好了。".into())
            }
            "run_program" => {
                let i = input!(RunProgram);
                return self.run_program(talk, i).await;
            }
            "command" => {
                let i = input!(RunCommand);
                return self.command(talk, i).await;
            }
            "command_output" => {
                let i = input!(CommandOutput);
                return self.command_output(talk, i).await;
            }
            "connectors" => {
                let i = input!(Connectors);
                return self.connectors(talk, i).await;
            }
            "use_connector" => {
                let i = input!(UseConnector);
                return self.use_connector(talk, i).await;
            }
            other => Err(format!("没有名叫 {other} 的工具")),
        })
    }

    async fn open(&mut self, talk: &mut Talk, i: OpenApp) -> Outcome {
        let app = if i.create { App::create(&i.name)? } else { App::open(&i.name)? };
        talk.step(format!("{} {}", if i.create { "新建应用" } else { "打开应用" }, i.name));
        if self.trial.as_ref().is_some_and(|t| t.name != i.name) {
            self.end_trial().await;
        }
        let files = file_list(&app);
        let place = app.root().display().to_string();
        self.take_app(app);
        // 应用打开时正在做的总是它自己，不用记。
        if self.live.is_none() {
            State { current: Some(i.name.clone()) }.save()?;
        }
        Ok(if i.create {
            format!("建好了 {}，还是空的，在 {place}。", i.name)
        } else {
            format!("在 {place}：\n{files}")
        })
    }

    /// 给大模型看一张图。
    fn show(&mut self, about: String, data: Vec<u8>) {
        self.pictures.push(Input::Picture { about, data });
    }

    /// 用到用户电脑上的一个地方：换成真正的路径，没同意过就问用户。
    async fn reach(
        &mut self,
        talk: &mut Talk,
        path: &str,
        write: bool,
    ) -> Result<Result<PathBuf, String>, Stopped> {
        let full = match self.hands().place(path, write) {
            Ok((full, false)) => full,
            Ok((full, true)) => return Ok(Ok(full)),
            Err(why) => return Ok(Err(why)),
        };
        let mut grants = Grants::load();
        let folder = if full.is_dir() { full.clone() } else { full.parent().unwrap_or(&full).into() };
        // 文件直接放在盘的根上时，只问这一个文件。
        let folder = if folder.parent().is_none() { full.clone() } else { folder };
        let what = if write { "改" } else { "看" };
        let question = format!("我要{what} {} 和它里面的东西，可以吗？", folder.display());
        let answer = talk.ask(&question, Vec::new(), &["可以", "不行"]).await?;
        talk.step("正在做下一步");
        match answer {
            Answer::Choice(0) => {}
            Answer::Choice(_) => return Ok(Err(format!("用户不让{what} {}", folder.display()))),
            Answer::Text(text) => return Ok(Err(format!("用户没有同意，他说：{text}"))),
        }
        if write { &mut grants.write } else { &mut grants.read }.push(folder);
        Ok(grants.save().map(|()| full))
    }

    /// 一次要求里第一次改源码以前，先存一份，`/撤回` 时用。
    fn before_change(&mut self) -> Result<(), String> {
        if let (false, Some(app)) = (self.kept, &self.app) {
            app.keep_before()?;
            self.kept = true;
        }
        Ok(())
    }

    /// 派几个帮手同时做事，都做完才返回。
    async fn helpers(&mut self, talk: &mut Talk, i: Helpers) -> Result<Outcome, Stopped> {
        if !(1..=6).contains(&i.tasks.len()) {
            return Ok(Err("一次派一到六个帮手".into()));
        }
        let writes = i.tasks.iter().any(|t| t.writes);
        if writes {
            if self.app.is_none() {
                return Ok(Err("还没有打开应用，先用 open_app".into()));
            }
            if let Err(why) = self.before_change() {
                return Ok(Err(why));
            }
            // 中途停下来的话，也算改过了。
            self.steps = Steps { changed: true, ..Steps::default() };
        }
        let (service, hands) = (self.service().clone(), self.hands());
        let one = |(n, task)| {
            let (service, hands) = (&service, hands.clone());
            async move { (n, helper::run(service, hands, task).await) }
        };
        let mut running: FuturesUnordered<_> = i.tasks.iter().enumerate().map(one).collect();
        let mut done: Vec<Option<Outcome>> = i.tasks.iter().map(|_| None).collect();
        loop {
            let left = i.tasks.iter().zip(&done).filter(|(_, d)| d.is_none());
            let left: Vec<_> = left.map(|(t, _)| t.title.as_str()).collect();
            if !left.is_empty() {
                talk.step(format!("{} 个帮手在做：{}", left.len(), left.join("、")));
            }
            let Some((n, end)) = talk.or_stop(running.next()).await? else { break };
            done[n] = Some(end);
        }
        self.touched = writes;
        let text = i.tasks.iter().zip(done).map(|(t, done)| match done {
            Some(Ok(text)) => format!("# {}\n\n{text}\n\n", t.title),
            Some(Err(why)) => format!("# {}\n\n没有做完：{why}\n\n", t.title),
            None => String::new(),
        });
        Ok(Ok(text.collect()))
    }

    async fn run_program(&mut self, talk: &mut Talk, i: RunProgram) -> Result<Outcome, Stopped> {
        let program = match computer::program(&i.program) {
            Ok(program) => program,
            Err(why) => return Ok(Err(why)),
        };
        let folder = match &i.folder {
            None => None,
            Some(folder) => match self.reach(talk, folder, true).await? {
                Ok(folder) => Some(folder),
                Err(why) => return Ok(Err(why)),
            },
        };
        let mut grants = Grants::load();
        if !self.free && !grants.run.contains(&program) {
            let line = i.args.iter().map(|a| format!(" {a}")).collect::<String>();
            let question = format!("我要运行一个程序，用来{}：\n{}{line}", i.why, program.display());
            match talk.ask(&question, Vec::new(), &["这次可以", "以后都可以", "不行"]).await? {
                Answer::Choice(0) => {}
                Answer::Choice(1) => {
                    grants.run.push(program.clone());
                    let _ = grants.save();
                }
                Answer::Choice(_) => return Ok(Err("用户不让运行".into())),
                Answer::Text(text) => return Ok(Err(format!("用户没有同意，他说：{text}"))),
            }
        }
        talk.step(format!("正在运行 {}", i.program));
        talk.or_stop(computer::run(&program, &i.args, folder.as_deref())).await
    }
}

/// 用户附上的东西：图直接给它看，别的告诉它在哪里。
fn attach(given: &mut Vec<PathBuf>, files: Vec<PathBuf>) -> Vec<Input> {
    let mut out = Vec::new();
    for file in files {
        let path = match computer::given(&file.to_string_lossy()) {
            Ok(path) => path,
            Err(why) => {
                out.push(Input::User(format!("（用户附上的东西用不了：{why}）")));
                continue;
            }
        };
        given.push(path.clone());
        let place = path.display();
        out.push(if path.is_dir() {
            Input::User(format!("（用户附上了文件夹 {place}，能用 list_folder 和 search_folder 看）"))
        } else {
            match computer::read(&path) {
                Ok(Content::Picture(data)) => {
                    Input::Picture { about: format!("用户附上的图，在 {place}"), data }
                }
                Ok(_) => Input::User(format!("（用户附上了文件 {place}，用 read_computer_file 读）")),
                Err(why) => Input::User(format!("（用户附上了文件 {place}，但是{why}）")),
            }
        });
    }
    out
}

/// 界面里不该有的写法，写进去以前就拦下。
fn shows_only(path: &str, text: &str) -> Result<(), String> {
    if !path.starts_with("ui/") {
        return Ok(());
    }
    let bad = crate::site::check(path, text);
    if bad.is_empty() {
        return Ok(());
    }
    Err(format!("没有写进去，先改这些：\n{}", bad.join("\n")))
}

fn plan_text(steps: &[PlanStep]) -> String {
    let now = steps.iter().position(|s| !s.done);
    let line = |(i, s): (usize, &PlanStep)| {
        let mark = if s.done { "✓" } else if Some(i) == now { "▸" } else { "·" };
        format!("{mark} {}", s.text)
    };
    steps.iter().enumerate().map(line).collect::<Vec<_>>().join("\n")
}

/// 发一轮，边收边报进度，同时听着用户有没有按停止。
async fn turn(
    chat: &mut Chat,
    talk: &mut Talk,
) -> Result<Result<crate::model::Reply, Failure>, Stopped> {
    let mut progress = Progress::default();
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
            done = &mut turn => return Ok(done),
            heard = talk.hear.recv() => match heard {
                None | Some(Command::Stop) => return Err(Stopped),
                Some(other) => talk.note(other),
            },
        }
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
    talk.say(Event::Say(format!("{why}在设置里选一家厂商，填上它的 key，再选一个模型，就能用了。")));
    talk.say(Event::Buttons(vec![("打开设置".into(), Action::Settings)]));
}

fn system() -> String {
    format!("{}{}", include_str!("../prompt.md"), manual()).replace("\r\n", "\n")
}

/// X 的手册。开头的 `---` 之间是给别的 agent 找手册用的，这里不需要。
fn manual() -> &'static str {
    SKILL.splitn(3, "---").nth(2).unwrap_or(SKILL).trim_start()
}

/// 界面调用应用的工具：转给宿主，再把结果送回界面。智能体正在忙时也照常用。
async fn answer_calls(mut calls: UnboundedReceiver<Wanted>, lines: Lines, pages: Pages) {
    while let Some(mut wanted) = calls.recv().await {
        let (lines, pages) = (lines.clone(), pages.clone());
        tokio::spawn(async move {
            let done = match (wanted.from, &mut wanted.what) {
                // 这两个窗口是 IDE 自己的，和应用没有关系，应用没有在运行也能用。
                (Which::Settings, What::Call { tool, args }) => setup::answer(tool, args.take()).await,
                (Which::Key, What::Key(ask, args)) => setup::store(ask, args),
                (Which::Settings | Which::Key, _) => Err("这个窗口里没有这件事".into()),
                _ => match lines.get(wanted.from).await {
                    Some(line) => {
                        let done = from_page(&line, &pages, &wanted).await;
                        if wanted.from == Which::App && !line.is_open() {
                            lines.broken.notify_one();
                        }
                        done
                    }
                    None => Err("软件没有在运行，稍等一下再试".into()),
                },
            };
            let stored = wanted.from == Which::Key && done.is_ok();
            let answer = match done {
                Ok(v) => json!({"id": wanted.id, "ok": v}),
                Err(why) => json!({"id": wanted.id, "error": why}),
            };
            pages.post(wanted.from, answer);
            if stored {
                pages.key_stored();
            }
        });
    }
}

async fn from_page(line: &Line, pages: &Pages, wanted: &Wanted) -> Result<Value, String> {
    let (tool, args) = match &wanted.what {
        What::Call { tool, args } => (tool, args),
        What::Pick { need, write } => return pick(line, pages, need, *write).await,
        What::Picked { need } => {
            let (strand, need) = line.need(need)?;
            return Ok(line.granted(&strand, &need.key).map_or(Value::Null, |g| g.show()));
        }
        What::Unpick { need } => {
            let (strand, need) = line.need(need)?;
            line.revoke(&strand, &need.key).await?;
            if !line.space().trial {
                folders::forget(&line.space().app, &strand, &need.key)?;
            }
            return Ok(Value::Null);
        }
        What::Key(..) => return Err("没有这个工具".into()),
    };
    let (strand, tool) = line.find(tool)?;
    let args = if args.is_null() { json!({}) } else { args.clone() };
    let (draft, value) = line.call(&strand, &tool, args).await?;
    let Some(draft) = draft else { return Ok(value) };
    // 应用规定这件事要人点头。界面也是大模型写的，不能由它代替用户，所以由窗口来问。
    let yes = wanted.from == Which::App
        && pages.confirm(&format!("要做这件事吗？\n\n{}", trial::plain(&value))).await;
    line.decide(draft, yes).await?;
    match (yes, wanted.from) {
        (true, _) => Ok(value),
        (false, Which::App) => Err("你没有同意，没有做".into()),
        (false, _) => Err(format!("这件事要用户点头，试运行时不真的做。草稿：{value}")),
    }
}

/// 请用户选一个文件夹或者程序放行给 `need`。选的窗口就是在问他同不同意，界面自己说了不算。
async fn pick(line: &Line, pages: &Pages, need: &str, write: bool) -> Result<Value, String> {
    let (strand, need) = line.need(need)?;
    let (key, space) = (need.key.clone(), line.space());
    if need.is_program() {
        if space.trial {
            // 试运行也是真的运行，用哪个程序要用户在对话里同意。
            let given = line.granted(&strand, &key);
            return given.map(|g| g.show()).ok_or(format!("试运行要先在 run 的 programs 里写明 {key} 是哪个程序"));
        }
        let Some(chosen) = pages.pick(Asked::Program).await? else { return Ok(Value::Null) };
        let what = Given::Program { program: computer::program(&chosen.to_string_lossy())? };
        return give(line, Grant { strand, key, what }).await;
    }
    let folder = if space.trial {
        let folder = folders::practice(&space.app).join(format!("{strand}.{key}"));
        std::fs::create_dir_all(&folder).map_err(|e| format!("建不了 {}：{e}", folder.display()))?;
        folder
    } else {
        match pages.pick(if write { Asked::Change } else { Asked::See }).await? {
            Some(chosen) => folders::check(&chosen)?,
            None => return Ok(Value::Null),
        }
    };
    give(line, Grant { strand, key, what: Given::Folder { folder, write } }).await
}

async fn give(line: &Line, new: Grant) -> Result<Value, String> {
    line.grant(new.clone()).await?;
    if !line.space().trial {
        folders::remember(&line.space().app, &new)?;
    }
    Ok(new.show())
}

/// 后台的主循环：一直等用户说话，窗口关了才结束。
///
/// `package` 是自己带着的应用，IDE 没有。`opened` 在应用打开以后（或者打不开时）调用一次。
pub async fn serve(
    mut talk: Talk,
    pages: Pages,
    calls: UnboundedReceiver<Wanted>,
    package: Option<(&Package, &Path)>,
    opened: impl FnOnce(Result<(), String>),
) {
    let lines = Lines::default();
    let page = tokio::spawn(answer_calls(calls, lines.clone(), pages.clone()));
    let mut agent = Agent::new(pages, lines.clone());
    match package {
        Some((package, exe)) => {
            let done = agent.wake(package, exe).await;
            if let Err(why) = &done {
                // 起不来也能修：智能体还在，用户说一声就行。
                talk.say(Event::Show);
                talk.say(Event::Say(format!("软件没有打开：{why}\n\n说一句“修好它”，我来改。")));
            } else if let Some(past) = agent.memory.history.last() {
                talk.say(Event::Say(past.said.clone()));
                talk.say(Event::Buttons(agent.buttons()));
            }
            opened(done);
        }
        None => {
            let app = State::load().current.and_then(|name| App::open(&name).ok());
            if let Some(app) = app {
                agent.take_app(app);
            }
            // 第一次打开，直接说要先做什么，不用等他打完一句话才知道。
            if matches!(Settings::load(), Ok(s) if s.vendors.is_empty()) {
                show_setup(&talk, "第一次用，先选一个大模型。");
            }
            opened(Ok(()));
        }
    }
    loop {
        let due = agent.timers.wait();
        let command = tokio::select! {
            command = talk.hear() => command,
            // 电脑可能睡过一觉，所以最多等一分钟就再看一次钟。
            () = sleep(Duration::from_secs(due.unwrap_or(0).min(60))), if due.is_some() => {
                if let Some(timer) = agent.timers.due() {
                    agent.on_time(&mut talk, timer).await;
                }
                continue;
            }
            // 留在后台的命令做完了，接着做后面的事。
            () = sleep(Duration::from_secs(1)), if agent.jobs.waiting() => {
                let news = agent.jobs.news();
                if !news.is_empty() {
                    agent.on_job(&mut talk, news).await;
                }
                continue;
            }
            () = lines.broken.notified() => {
                agent.revive(&talk).await;
                continue;
            }
        };
        let Some(command) = command else { break };
        match command {
            Command::Submit(text) => {
                if let Some(text) = agent.slash(&mut talk, text).await {
                    agent.handle(&mut talk, text).await;
                }
            }
            Command::Files(files) => talk.files.extend(files),
            Command::Mic => crate::voice::listen(&mut talk).await,
            Command::Back => agent.back(&mut talk).await,
            Command::Stop | Command::Answer(..) => {}
        }
        if agent.leave {
            break;
        }
    }
    agent.jobs.stop().await;
    agent.close().await;
    page.abort();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manual_has_no_front_matter() {
        let s = system();
        assert!(!s.contains("description:"));
        assert!(s.contains("# 写 X 代码"));
    }

    /// 提示词里的例子会被照着写，自己先要合规矩，提到的工具也要真的有。
    #[test]
    fn prompt_keeps_its_own_rules() {
        // Windows 上检出的文件可能是 CRLF 换行。
        let prompt = include_str!("../prompt.md").replace("\r\n", "\n");
        for (kind, file) in [("html", "ui/index.html"), ("js", "ui/main.js")] {
            let start = format!("```{kind}\n");
            let mut code = prompt.split(&start).skip(1).peekable();
            assert!(code.peek().is_some());
            for part in code {
                let part = part.split("```").next().unwrap();
                assert_eq!(crate::site::check(file, part), Vec::<String>::new());
            }
        }
        let names: Vec<_> = tools().iter().map(|t| t.name).collect();
        for name in ["open_app", "propose_plan", "call_tool", "deliver", "helpers", "save_skill", "schedule", "command", "connectors", "use_connector", "find_code"] {
            assert!(names.contains(&name) && prompt.contains(&format!("`{name}`")), "{name}");
        }
    }

    #[test]
    fn plan_marks_the_current_step() {
        let step = |text: &str, done| PlanStep { text: text.into(), done };
        let text = plan_text(&[step("写账本", true), step("写界面", false), step("试用", false)]);
        assert_eq!(text, "✓ 写账本\n▸ 写界面\n· 试用");
    }
}
