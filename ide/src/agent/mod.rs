//! 智能体：把用户的话交给大模型，执行它要的工具，直到做完。
//!
//! IDE 和每个做出来的应用里是同一个智能体。区别只有一处：在应用里，它改的是自己，
//! 做好以后换到正在用的窗口上；在 IDE 里，做好以后打开应用，IDE 关掉自己。

mod progress;
mod talk;
mod tools;
mod trial;

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use serde_json::{json, Value};
use tokio::{
    sync::{mpsc::UnboundedReceiver, watch, Notify},
    time::{sleep, timeout},
};

pub use talk::{Stopped, Talk};

use crate::{
    apps::{all, find_exe, shelf, App, Memory, Notes, State},
    computer::{self, Content, Grants},
    host::Line,
    model::{Call, Chat, Delta, Failure, Input, Stop},
    payload::Package,
    process,
    screen::{Pages, Wanted, Which},
    settings::Settings,
    ui::{Action, Command, Event, Mode},
    web,
};
use progress::Progress;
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
    /// 这次对话用的设置。用户改了设置就换一个新的对话。
    settings: Settings,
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
            settings: Settings::default(),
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
        if settings != self.settings {
            self.chat = None;
            self.blind = false;
            self.settings = settings;
        }
        self.plan.clear();
        self.delivered = None;
        self.asking = text.clone();
        let end = self.work(talk, &text).await;
        talk.say(Event::Mode(Mode::Idle));
        talk.say(Event::Plan(String::new()));
        let said = match end {
            Ok(Ok(said)) => said,
            Ok(Err(failure)) => {
                // 出错的对话接着用多半还是错，下次重新开始。
                self.chat = None;
                if failure.key {
                    talk.say(Event::Input(text));
                    show_setup(talk, &format!("{}。", failure.why));
                    return;
                }
                format!("没有做完：{}。写好的部分都留着，可以接着说。", failure.why)
            }
            Err(Stopped) => "已经停下。写好的部分都留着。".into(),
        };
        if self.leave {
            // 要说的话由刚打开的应用来说，打开以前已经记下。
            talk.say(Event::Quit);
            return;
        }
        self.remember(&said);
        talk.say(Event::Say(said));
        talk.say(Event::Buttons(self.buttons()));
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
        let (mut tries, mut too_long, mut pushed) = (0, 0, 0);
        for _ in 0..MAX_TURNS {
            if self.tokens > MAX_TOKENS && self.chat.is_some() {
                input = match self.shorten(talk, input).await? {
                    Ok(input) => input,
                    Err(failure) => return Ok(Err(failure)),
                };
            }
            let chat = match &mut self.chat {
                Some(chat) => chat,
                None => {
                    let service = self.settings.model.as_ref().expect("调用前检查过");
                    self.tokens = 0;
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
                Err(failure) => return Ok(Err(failure)),
            };
            tries = 0;
            self.tokens = reply.tokens;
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

    /// 对话快装不下了：让它写一份交接，换一个新的对话接着做。返回新对话的开头。
    async fn shorten(
        &mut self,
        talk: &mut Talk,
        mut input: Vec<Input>,
    ) -> Result<Result<Vec<Input>, Failure>, Stopped> {
        talk.step("对话太长，正在整理");
        let ask = "对话快装不下了，马上换一个新的对话接着做。现在不要调用工具，只写一份交接：\
                   用户要什么，已经做好什么，定下了哪些做法和原因，试过哪些不行，接下来一步一步做什么。\
                   源码在磁盘上，不用抄。";
        input.push(Input::User(ask.into()));
        let chat = self.chat.as_mut().expect("调用前检查过");
        chat.add(input);
        let reply = turn(chat, talk).await?;
        self.chat = None;
        self.tokens = 0;
        // 写不出交接也能接着做，源码和要求都还在。
        let notes = reply.map(|r| r.text).unwrap_or_default();
        let asking = self.asking.clone();
        let start = self.first_words(&asking);
        Ok(Ok(vec![Input::User(format!("{start}\n\n# 前面做到哪里（你自己写的交接）\n\n{notes}\n\n接着做。"))]))
    }

    /// 新的对话要先说明现在的情况，接着说的就不用。
    fn first_words(&mut self, text: &str) -> String {
        let mut news = String::new();
        if let Some(live) = &mut self.live {
            news.push_str(&live.news());
        }
        let problems = self.pages.problems(Which::App);
        if !problems.is_empty() {
            news.push_str(&format!("界面的脚本错误：\n{}\n", problems.join("\n")));
        }
        if !news.is_empty() {
            news = format!("（用户正在用的软件刚才出了问题：\n{news}）\n\n");
        }
        if self.chat.is_some() {
            return format!("{news}{text}");
        }
        let mut now = String::new();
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
                if !files.contains("ui/index.html") && !files.starts_with("还没有") {
                    now.push_str("它还没有 ui/ 界面，是旧的做法。要改它时，先改成有自己窗口的软件。\n");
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
        let notes = Notes::load();
        if !notes.trim().is_empty() {
            now.push_str(&format!("你记着的关于用户的事：\n{notes}\n"));
        }
        format!("# 现在的情况\n\n{now}\n# 用户说\n\n{news}{text}")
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
            let changes = ["write_file", "edit_file", "delete_file", "restore_version"];
            if !failed && changes.contains(&call.name.as_str()) {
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
            "list_files" => {
                let _ = input!(Nothing);
                let files = app!().files();
                Ok(files.iter().map(|(p, n)| format!("{p}（{n} 字节）\n")).collect())
            }
            "read_file" => app!().read(&input!(PathOnly).path),
            "search_files" => app!().search(&input!(Search).text),
            "write_file" => {
                let i = input!(WriteFile);
                let app = app!();
                ok!(shows_only(&i.path, &i.content));
                app.write(&i.path, &i.content).map(|()| format!("写好了 {}。", i.path))
            }
            "edit_file" => {
                let i = input!(EditFile);
                let app = app!();
                ok!(shows_only(&i.path, &i.new));
                app.edit(&i.path, &i.old, &i.new).map(|()| format!("改好了 {}。", i.path))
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
                let done = talk.or_stop(app!().test()).await?;
                self.steps.tested = done.is_ok();
                done
            }
            "run" => {
                let i = input!(Run);
                return self.launch(talk, i).await;
            }
            "look" => {
                let _ = input!(Nothing);
                return self.look(talk).await;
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
                let app = app!();
                app.restore(i.version).map(|()| format!("源码换成了第 {} 版。", i.version))
            }
            "remember" => {
                let i = input!(Remember);
                Notes::change(i.add.as_deref(), i.remove.as_deref())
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
            "search_web" => {
                let i = input!(Words);
                talk.step(format!("正在网上找：{}", i.words));
                talk.or_stop(web::search(&self.pages, &i.words)).await?
            }
            "read_web" => {
                let i = input!(Url);
                talk.step("正在看网页");
                talk.or_stop(web::read(&self.pages, &i.url)).await?
            }
            "list_folder" => {
                let i = input!(PathOnly);
                let path = ok!(self.reach(talk, &i.path, false).await?);
                computer::list(&path)
            }
            "read_computer_file" => {
                let i = input!(PathOnly);
                let path = ok!(self.reach(talk, &i.path, false).await?);
                match ok!(computer::read(&path)) {
                    Content::Text(text) => Ok(text),
                    Content::Picture(data) => {
                        self.show(path.display().to_string(), data);
                        Ok("图在后面。".into())
                    }
                }
            }
            "search_folder" => {
                let i = input!(SearchFolder);
                let path = ok!(self.reach(talk, &i.path, false).await?);
                talk.step("正在找文件");
                let work = tokio::task::spawn_blocking(move || computer::search(&path, &i.text));
                talk.or_stop(work).await?.unwrap_or_else(|e| Err(format!("找的时候出错：{e}")))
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
            other => Err(format!("没有名叫 {other} 的工具")),
        })
    }

    async fn open(&mut self, talk: &mut Talk, i: OpenApp) -> Outcome {
        let app = if i.create { App::create(&i.name)? } else { App::open(&i.name)? };
        talk.step(format!("{} {}", if i.create { "新建应用" } else { "打开应用" }, i.name));
        if self.trial.as_ref().is_some_and(|t| t.name != i.name) {
            self.end_trial().await;
        }
        let files: String = app.files().iter().map(|(p, n)| format!("{p}（{n} 字节）\n")).collect();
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
        let full = match computer::real(path) {
            Ok(full) => full,
            Err(why) => return Ok(Err(why)),
        };
        let mut grants = Grants::load();
        if grants.allows(&full, write) {
            return Ok(Ok(full));
        }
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
        if !grants.run.contains(&program) {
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
                Some(Command::Submit(text)) => talk.extra.push(text),
                _ => {}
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

fn system() -> String {
    // 开头的 `---` 之间是给别的 agent 找手册用的，这里不需要。
    let skill = SKILL.splitn(3, "---").nth(2).unwrap_or(SKILL);
    format!("{}{}", include_str!("../prompt.md"), skill.trim_start())
}

/// 界面调用应用的工具：转给宿主，再把结果送回界面。智能体正在忙时也照常用。
async fn answer_calls(mut calls: UnboundedReceiver<Wanted>, lines: Lines, pages: Pages) {
    while let Some(wanted) = calls.recv().await {
        let (lines, pages) = (lines.clone(), pages.clone());
        tokio::spawn(async move {
            let done = match lines.get(wanted.from).await {
                Some(line) => {
                    let done = from_page(&line, &pages, &wanted).await;
                    if wanted.from == Which::App && !line.is_open() {
                        lines.broken.notify_one();
                    }
                    done
                }
                None => Err("软件没有在运行，稍等一下再试".into()),
            };
            let answer = match done {
                Ok(v) => json!({"id": wanted.id, "ok": v}),
                Err(why) => json!({"id": wanted.id, "error": why}),
            };
            pages.post(wanted.from, answer);
        });
    }
}

async fn from_page(line: &Line, pages: &Pages, wanted: &Wanted) -> Result<Value, String> {
    let (strand, tool) = line.find(&wanted.tool)?;
    let args = if wanted.args.is_null() { json!({}) } else { wanted.args.clone() };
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
            opened(Ok(()));
        }
    }
    loop {
        let command = tokio::select! {
            command = talk.hear() => command,
            () = lines.broken.notified() => {
                agent.revive(&talk).await;
                continue;
            }
        };
        let Some(command) = command else { break };
        match command {
            Command::Submit(text) => agent.handle(&mut talk, text).await,
            Command::Mic => crate::voice::listen(&mut talk).await,
            Command::Back => agent.back(&mut talk).await,
            Command::Stop | Command::Answer(..) => {}
        }
        if agent.leave {
            break;
        }
    }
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

    #[test]
    fn plan_marks_the_current_step() {
        let step = |text: &str, done| PlanStep { text: text.into(), done };
        let text = plan_text(&[step("写账本", true), step("写界面", false), step("试用", false)]);
        assert_eq!(text, "✓ 写账本\n▸ 写界面\n· 试用");
    }
}
