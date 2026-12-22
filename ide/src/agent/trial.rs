//! 试运行、交付、换上新版本、退回上一版。

use std::{
    collections::BTreeSet,
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};

use serde_json::Value;
use tokio::{
    io::{AsyncBufReadExt, BufReader},
};

use super::*;
use crate::{
    apps::{copy_data, data, find_exe, Image},
    folders::{self, Given, Grant},
    host::{Host, Permits, Space},
    payload::{self, Manifest},
    settings::group,
    site::Site,
};

/// 另起的一份新版本，用复制出来的数据，用户看不到。
pub(super) struct Trial {
    pub name: String,
    host: Host,
    site: Site,
    images: Vec<Image>,
    permits: Permits,
}

/// 用户正在用的那一份。
pub(super) struct Live {
    pub about: Manifest,
    pub exe: PathBuf,
    /// 起不来或者中途停了就是空的。
    host: Option<Host>,
    images: Vec<Image>,
    /// 自己又拉起来几次，一直起不来就不再试。
    revived: u32,
}

impl Live {
    pub fn news(&mut self) -> String {
        self.host.as_mut().map(Host::news).unwrap_or_default()
    }
}

/// 应用的 exe 里带着的工具。
const TOOLS: [&str; 4] = ["x", "xhost", "xtest", "xideset"];

impl Agent {
    /// 正在用的是不是手上这个应用。
    pub(super) fn is_live(&self) -> bool {
        let name = self.app.as_ref().map(|a| &a.name);
        self.live.as_ref().is_some_and(|l| Some(&l.about.name) == name)
    }

    fn trial_data(name: &str) -> PathBuf {
        crate::settings::home().join("trial").join(name)
    }

    /// 编译并试运行。
    pub(super) async fn launch(&mut self, talk: &mut Talk, i: Run) -> Result<Outcome, Stopped> {
        let Some(app) = &self.app else {
            return Ok(Err("还没有打开应用，先用 open_app".into()));
        };
        let name = app.name.clone();
        let site = match app.site() {
            Ok(Some(site)) => site,
            Ok(None) => {
                return Ok(Err("还没有界面。写 ui/index.html 和 ui/app.json，用户要看得到、点得到".into()))
            }
            Err(why) => return Ok(Err(why)),
        };
        let bad: Vec<_> = site
            .files
            .iter()
            .flat_map(|(p, d)| crate::site::check(&format!("ui/{p}"), &String::from_utf8_lossy(d)))
            .collect();
        if !bad.is_empty() {
            return Ok(Err(format!("界面里有不能用的写法：\n{}", bad.join("\n"))));
        }
        talk.step("正在编译");
        let images = match talk.or_stop(app.build()).await? {
            Ok(images) => images,
            Err(why) => return Ok(Err(why)),
        };
        let permits = match self.permit(talk, &images, &i).await? {
            Ok(permits) => permits,
            Err(why) => return Ok(Err(why)),
        };
        self.end_trial().await;
        talk.step("正在试运行");
        let started = talk.or_stop(self.start_trial(&name, site, images, permits, &i.files)).await?;
        Ok(match started {
            Ok(text) => {
                self.steps.ran = true;
                Ok(text)
            }
            Err(why) => Err(why),
        })
    }

    async fn start_trial(
        &mut self,
        name: &str,
        site: Site,
        images: Vec<Image>,
        permits: Permits,
        files: &[PracticeFile],
    ) -> Outcome {
        let state = Self::trial_data(name);
        let _ = fs::remove_dir_all(&state);
        fs::create_dir_all(&state).map_err(|e| format!("建不了 {}：{e}", state.display()))?;
        match self.live.as_ref().filter(|l| l.about.name == name).and_then(|l| l.host.as_ref()) {
            Some(host) => host.line.save_to(&state).await?,
            None => copy_data(name, &state)?,
        }
        let space = Space { app: name.into(), state, trial: true };
        let host = Host::start(&images, permits.clone(), space).await?;
        let _ = fs::remove_dir_all(folders::practice(name));
        for f in files {
            let (strand, need) = host.line.need(&f.need)?;
            folders::put_practice(name, &strand, &need.key, &f.path, &f.text)?;
        }
        let mut note = String::new();
        if host.line.needs().iter().any(|(_, n)| !n.is_program()) {
            note = format!(
                "\n\n要用户选文件夹的依赖还没有选，和用户第一次打开时一样。试运行里 x.pick 不弹窗口，直接给一个\
                 练习用的文件夹，里面是 run 的 files 写的文件；用 try_ui 点一下选文件夹的按钮再接着试。\n{}",
                host.waits()
            );
        }
        self.lines.set(Which::Trial, Some(host.line.clone()));
        let tools = host.line.tools().await?;
        let trial = Trial { name: name.into(), host, site: site.clone(), images, permits };
        self.trial = Some(trial);
        self.pages.open(Which::Trial, site).await?;
        sleep(Duration::from_millis(600)).await;
        let text = self.pages.script(Which::Trial, "return ui.text()").await?;
        let text = text.as_str().unwrap_or("").trim().to_string();
        let wrong = self.trial_problems();
        if !wrong.is_empty() {
            return Err(format!("启动了，但是有错误：\n{wrong}\n界面上的文字：\n{text}"));
        }
        if text.is_empty() {
            return Err("启动了，但是界面是空的，什么字都没有".into());
        }
        Ok(format!("新版本在试运行，没有错误。\n界面上的文字：\n{text}\n\n可以调用的工具：\n{tools}{note}"))
    }

    /// 上次看过以后，试运行的这一份出了什么错。
    fn trial_problems(&mut self) -> String {
        let mut wrong = self.pages.problems(Which::Trial).join("\n");
        if let Some(trial) = &mut self.trial {
            let news = trial.host.news();
            if !news.is_empty() {
                wrong.push_str(&format!("\n{news}"));
            }
            if !trial.host.is_running() {
                wrong.push_str(&format!("\n应用停了：\n{}", trial.host.log(15)));
            }
        }
        wrong.trim().to_string()
    }

    pub(super) async fn end_trial(&mut self) {
        self.lines.set(Which::Trial, None);
        if let Some(trial) = self.trial.take() {
            self.pages.close(Which::Trial);
            trial.host.stop().await;
            let _ = fs::remove_dir_all(Self::trial_data(&trial.name));
            let _ = fs::remove_dir_all(folders::practice(&trial.name));
        }
        self.pages.problems(Which::Trial);
    }

    pub(super) async fn look(&mut self, talk: &mut Talk, i: LookAt) -> Result<Outcome, Stopped> {
        if self.trial.is_none() {
            return Ok(Err("没有在试运行，先用 run".into()));
        }
        if self.blind {
            self.steps.looked = true;
            return Ok(Err("你用的模型不会看图。用 try_ui 读界面上的文字和元素的位置、大小、颜色来检查".into()));
        }
        talk.step("正在看界面的样子");
        let pages = self.pages.clone();
        let shot = async {
            if i.dark {
                pages.shade(Which::Trial, Some(true)).await?;
                sleep(Duration::from_millis(300)).await;
            }
            let data = pages.shot(Which::Trial).await;
            if i.dark {
                pages.shade(Which::Trial, None).await?;
            }
            data
        };
        Ok(match talk.or_stop(shot).await? {
            Ok(data) => {
                self.steps.looked = true;
                let when = if i.dark { "系统是深色时，" } else { "" };
                self.show(format!("{when}试运行的界面现在是这样："), data);
                Ok("截图在后面。".into())
            }
            Err(why) => Err(why),
        })
    }

    pub(super) async fn try_ui(&mut self, talk: &mut Talk, code: &str) -> Result<Outcome, Stopped> {
        if self.trial.is_none() {
            return Ok(Err("没有在试运行，先用 run".into()));
        }
        talk.step("正在试用界面");
        let done = talk.or_stop(self.pages.script(Which::Trial, code)).await?;
        sleep(Duration::from_millis(200)).await;
        let text = self.pages.script(Which::Trial, "return ui.text()").await;
        let text = text.ok().and_then(|t| t.as_str().map(str::to_string)).unwrap_or_default();
        let wrong = self.trial_problems();
        let mut after = format!("界面上的文字：\n{}", text.trim());
        let files = self.trial.as_ref().map(|t| folders::show_practice(&t.name)).unwrap_or_default();
        if !files.is_empty() {
            after.push_str(&format!("\n\n练习用的文件夹里现在有：\n{files}"));
        }
        Ok(match done {
            Err(why) => Err(format!("没有做完：{why}\n{wrong}\n{after}")),
            Ok(_) if !wrong.is_empty() => Err(format!("有错误：\n{wrong}\n{after}")),
            Ok(value) => {
                self.steps.tried = true;
                let value = if value.is_null() { String::new() } else { format!("返回：{value}\n") };
                Ok(format!("{value}{after}"))
            }
        })
    }

    pub(super) async fn call_tool(
        &mut self,
        talk: &mut Talk,
        i: CallTool,
    ) -> Result<Outcome, Stopped> {
        let live = self.is_live();
        let line = match (&self.trial, &self.live) {
            (Some(trial), _) => trial.host.line.clone(),
            (None, Some(Live { host: Some(host), .. })) if live => host.line.clone(),
            _ => return Ok(Err("应用没有运行，先用 run".into())),
        };
        let trying = self.trial.is_some();
        talk.step(format!("正在{} {}", if trying { "试用" } else { "使用" }, i.tool));
        let (draft, value) = match talk.or_stop(line.call(&i.strand, &i.tool, i.args)).await? {
            Ok(done) => done,
            Err(why) => return Ok(Err(format!("{why}\n{}", self.trial_problems()))),
        };
        let Some(draft) = draft else {
            return Ok(Ok(value.to_string()));
        };
        // 应用自己规定了这件事要人同意，不能由大模型代替用户点头。
        let question = format!("软件准备做这件事，要你同意才会真的执行：\n{}", plain(&value));
        let answer = match talk.ask(&question, Vec::new(), &["同意", "不同意"]).await {
            Ok(answer) => answer,
            Err(stopped) => {
                let _ = line.decide(draft, false).await;
                return Err(stopped);
            }
        };
        let yes = matches!(answer, Answer::Choice(0));
        if let Answer::Text(text) = answer {
            talk.extra.push(text);
        }
        talk.step("正在做下一步");
        Ok(match talk.or_stop(line.decide(draft, yes)).await? {
            Ok(_) if yes => Ok("用户同意了，已经执行。".into()),
            Ok(_) => Err("用户不同意，没有执行".into()),
            Err(why) => Err(why),
        })
    }

    pub(super) fn log(&mut self) -> Outcome {
        let live = self.is_live();
        let host = match (&mut self.trial, &mut self.live) {
            (Some(trial), _) => &mut trial.host,
            (None, Some(Live { host: Some(host), .. })) if live => host,
            _ => return Err("应用没有运行，先用 run".into()),
        };
        let state = if host.is_running() { "正在运行" } else { "已经停了" };
        Ok(format!("{state}\n{}{}", host.news(), host.log(60)))
    }

    /// 交付。在 IDE 里是做成 exe 并打开，在应用里是换到正在用的窗口上。
    pub(super) async fn deliver(&mut self, talk: &mut Talk, i: Deliver) -> Result<Outcome, Stopped> {
        let said = i.said.trim().to_string();
        if said.is_empty() {
            return Ok(Err("said 不能是空的，告诉用户做好了什么、怎么用".into()));
        }
        let steps = &self.steps;
        let missing: Vec<_> = [
            (steps.tested, "test 要通过"),
            (steps.ran && self.trial.is_some(), "run 要没有错误"),
            (steps.looked, "用 look 看过界面"),
            (steps.tried, "用 try_ui 像用户一样操作过主要的功能，没有错误"),
        ]
        .into_iter()
        .filter_map(|(done, what)| (!done).then_some(what))
        .collect();
        if !missing.is_empty() {
            return Ok(Err(format!("现在的源码还不能交付，还差：{}", missing.join("；"))));
        }
        let live = self.is_live();
        talk.step(if live { "正在换上新版本" } else { "正在做成软件" });
        // 从这里开始不听停止：做到一半停下，用户手里的软件就坏了。
        let trial = self.trial.as_ref().expect("上面检查过");
        let new = (trial.site.clone(), trial.images.clone(), trial.permits.clone());
        self.end_trial().await;
        if live {
            if let Err(why) = self.swap(talk, new).await {
                self.steps.ran = false;
                return Ok(Err(why));
            }
        } else if let Err(why) = self.open_new(talk, new, &said).await {
            self.steps.ran = false;
            return Ok(Err(why));
        }
        self.steps = Steps::default();
        self.delivered = Some(said);
        Ok(Ok("交付了。".into()))
    }

    /// 做成 exe。返回它的目录信息。
    fn pack(
        &self,
        exe: &Path,
        (site, images, permits): &(Site, Vec<Image>, Permits),
    ) -> Result<Manifest, String> {
        let app = self.app.as_ref().expect("打开过应用");
        let version = app.versions().last().map_or(1, |n| n + 1);
        let read = |path: &Path| {
            fs::read(path).map_err(|e| format!("读不了 {}：{e}", path.display()))
        };
        let mut parts = Vec::new();
        let mut list = Vec::new();
        for image in images {
            // 工具的说明在旁边的文件里，少了它宿主就不知道有哪些工具。
            let about = image.path.with_extension("tools.json");
            let about = about.exists().then_some(&about);
            for path in [Some(&image.path), about].into_iter().flatten() {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                parts.push((format!("image/{name}"), read(path)?));
            }
            let name = image.path.file_name().unwrap_or_default();
            list.push(Image { path: name.into(), ..image.clone() });
        }
        for (path, data) in site.files.iter() {
            parts.push((format!("ui/{path}"), data.clone()));
        }
        for (path, _) in app.files() {
            parts.push((format!("src/{path}"), app.read(&path)?.into_bytes()));
        }
        for name in TOOLS {
            let path = process::tool(name);
            let file = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            parts.push((format!("tool/{file}"), read(&path)?));
        }
        let about = Manifest {
            name: app.name.clone(),
            look: site.look.clone(),
            version,
            permits: permits.clone(),
            images: list,
            ..Manifest::default()
        };
        let title = &site.look.title;
        // 应用里的智能体用自己做底，IDE 用旁边的 xide。
        let base = self.live.as_ref().map_or_else(|| process::tool("xide"), |l| l.exe.clone());
        payload::write(&base, exe, about.clone(), parts, |exe| set_icon(exe, title))?;
        Ok(about)
    }

    /// 做成 exe，打开它，等它说好了。IDE 接着就关掉自己。
    async fn open_new(
        &mut self,
        talk: &mut Talk,
        new: (Site, Vec<Image>, Permits),
        said: &str,
    ) -> Result<(), String> {
        let name = self.app.as_ref().expect("打开过应用").name.clone();
        let old = find_exe(&name);
        let exe = shelf().join(format!("{}.exe", new.0.look.title));
        if old.as_ref() != Some(&exe) && exe.exists() {
            return Err(format!("已经有一个叫“{}”的软件，在 ui/app.json 里换个 title", new.0.look.title));
        }
        let about = self.pack(&exe, &new)?;
        // 先记下来，打开的应用要接着说这些话。
        self.remember(said);
        talk.step("正在打开软件");
        let mut c = tokio::process::Command::new(&exe);
        c.arg("--take-over").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
        let failed = |e: std::io::Error| format!("打不开 {}：{e}", exe.display());
        let mut child = c.spawn().map_err(failed)?;
        let mut lines = BufReader::new(child.stdout.take().expect("接了管道")).lines();
        let answer = timeout(Duration::from_secs(90), lines.next_line()).await;
        match answer {
            Ok(Ok(Some(line))) if line == "ready" => {}
            Ok(Ok(Some(line))) => {
                let _ = child.kill().await;
                return Err(format!("软件打开了，但是{line}"));
            }
            _ => {
                let _ = child.kill().await;
                return Err("软件没有打开".into());
            }
        }
        self.app.as_ref().expect("打开过应用").keep_version(about.version)?;
        // 改过名字的，旧的那个放进回收站，不留两个。
        if let Some(old) = old.filter(|old| *old != exe) {
            let _ = computer::to_bin(&old);
        }
        // 应用里也能做另一个软件，那时它自己不用关。
        self.leave = self.live.is_none();
        Ok(())
    }

    /// 换到用户正在用的窗口上，数据留着。换不上就还是旧的。
    async fn swap(&mut self, talk: &Talk, new: (Site, Vec<Image>, Permits)) -> Result<(), String> {
        let live = self.live.as_ref().expect("调用前检查过");
        let (exe, look) = (live.exe.clone(), live.about.look.clone());
        // 先写好新的 exe 再换：新版本读得了旧数据，反过来不行，中途断电也接得上。
        let old = fs::read(&exe).map_err(|e| format!("读不了 {}：{e}", exe.display()))?;
        let about = self.pack(&exe, &new)?;
        if let Err(why) = self.change_host(&new).await {
            payload::put(&exe, |file| file.write_all(&old))?;
            return Err(why);
        }
        self.app.as_ref().expect("打开过应用").keep_version(about.version)?;
        let live = self.live.as_mut().expect("上面用过");
        live.about = about;
        live.images = new.1;
        live.revived = 0;
        self.pages.problems(Which::App);
        let shown = self.pages.open(Which::App, new.0.clone()).await;
        talk.say(Event::Look(Box::new((look, new.0.look))));
        shown
    }

    /// 正在用的宿主换成新的镜像和权限。不成时旧的接着用。
    async fn change_host(
        &mut self,
        (_, images, permits): &(Site, Vec<Image>, Permits),
    ) -> Result<(), String> {
        let live = self.live.as_mut().expect("调用前检查过");
        let space = own_space(&live.about.name);
        if let Some(host) = live.host.as_mut().filter(|h| h.permits == *permits && h.can_replace(images)) {
            return host.replace(images).await;
        }
        // 权限变了，或者多要了还没有选的文件夹，要重新启动。停下以前数据已经存好，不会丢。
        self.lines.starting(Which::App);
        if let Some(old) = live.host.take() {
            old.stop().await;
        }
        let done = match Host::start(images, permits.clone(), space.clone()).await {
            Ok(new) => {
                live.host = Some(new);
                Ok(())
            }
            Err(why) => {
                let old = Host::start(&live.images, live.about.permits.clone(), space);
                live.host = old.await.ok();
                Err(why)
            }
        };
        self.lines.set(Which::App, live.host.as_ref().map(|h| h.line.clone()));
        done
    }

    /// 退回上一版。用户按按钮，不经过大模型。
    pub(super) async fn back(&mut self, talk: &mut Talk) {
        let Some(live) = &self.live else { return };
        let (name, now) = (live.about.name.clone(), live.about.version);
        talk.say(Event::Mode(Mode::Working));
        talk.step("正在退回上一版");
        let done = match App::open(&name) {
            Ok(app) => {
                self.take_app(app);
                self.go_back(talk, now).await
            }
            Err(why) => Err(why),
        };
        talk.say(Event::Mode(Mode::Idle));
        self.asking = "（按了“退回上一版”）".into();
        let said = match done {
            Ok(n) => {
                self.aside.push(format!(
                    "用户按了“退回上一版”，源码和正在用的软件都换成了第 {n} 版，以前读过的源码要重新读。"
                ));
                format!("已经退回第 {n} 版，数据都在。")
            }
            Err(why) if why.contains("接不上") => {
                "新版本改了数据的存法，旧版本读不了现在的数据，所以没有退。\n\n\
                 说一句“改回上一版的样子，数据留着”，我来改。"
                    .into()
            }
            Err(why) => format!("没有退回去，现在还是新的这一版：{why}"),
        };
        self.remember(&said);
        self.delivered = None;
        talk.say(Event::Say(said));
        talk.say(Event::Buttons(self.buttons()));
    }

    async fn go_back(&mut self, talk: &Talk, now: u32) -> Result<u32, String> {
        self.end_trial().await;
        let app = self.app.as_ref().expect("刚打开");
        let all = app.versions();
        let last = *all.iter().rev().find(|n| **n < now).ok_or("没有更早的版本")?;
        app.restore(last)?;
        let permits = self.live.as_ref().expect("调用前检查过").about.permits.clone();
        let made = match (app.site(), app.build().await) {
            (Ok(Some(site)), Ok(images)) => Ok((site, images)),
            (Err(why), _) | (_, Err(why)) => Err(why),
            (Ok(None), _) => Err("那一版没有界面".into()),
        };
        let done = match made {
            // 旧版本要的权限用户都同意过，多出来的不给。
            Ok((site, images)) => {
                let permits = narrow(&permits, &images);
                self.swap(talk, (site, images, permits)).await
            }
            Err(why) => Err(why),
        };
        if done.is_err() {
            self.app.as_ref().expect("刚打开").restore(now)?;
        }
        done.map(|()| last)
    }

    /// 应用打开时：放好工具和镜像，启动，显示界面。
    pub(super) async fn wake(&mut self, package: &Package, exe: &Path) -> Result<(), String> {
        let about = package.about.clone();
        process::use_tools(package.tools()?);
        package.restore_source()?;
        self.take_app(App::open(&about.name)?);
        let images = package.images()?;
        let site = package.site()?;
        let live =
            Live { about, exe: exe.into(), host: None, images, revived: 0 };
        self.live = Some(live);
        self.timers = Timers::load(self.owner());
        // 先显示界面，数据紧跟着就来。
        let pages = self.pages.clone();
        let (shown, started) = tokio::join!(pages.open(Which::App, site), async {
            let live = self.live.as_ref().expect("上面写好");
            let space = own_space(&live.about.name);
            Host::start(&live.images, live.about.permits.clone(), space).await
        });
        let host = started.inspect_err(|_| self.lines.set(Which::App, None))?;
        self.lines.set(Which::App, Some(host.line.clone()));
        self.live.as_mut().expect("上面写好").host = Some(host);
        shown
    }

    /// 正在用的那一份自己停了：重新拉起来。
    pub(super) async fn revive(&mut self, talk: &Talk) {
        let Some(live) = &mut self.live else { return };
        if live.host.as_mut().is_some_and(Host::is_running) {
            return;
        }
        live.revived += 1;
        self.lines.starting(Which::App);
        let log = live.host.take().map(|h| h.log(15)).unwrap_or_default();
        let space = own_space(&live.about.name);
        let started = if live.revived > 3 {
            Err(format!("停了好几次：\n{log}"))
        } else {
            Host::start(&live.images, live.about.permits.clone(), space).await
        };
        match started {
            Ok(host) => {
                self.lines.set(Which::App, Some(host.line.clone()));
                live.host = Some(host);
            }
            Err(why) => {
                self.lines.set(Which::App, None);
                talk.say(Event::Show);
                talk.say(Event::Say(format!("软件停了，没有重新启动起来：{why}\n\n说一句“修好它”，我来改。")));
            }
        }
    }

    /// 窗口关了：数据存好再停。
    pub(super) async fn close(mut self) {
        self.end_trial().await;
        if let Some(host) = self.live.and_then(|l| l.host) {
            host.stop().await;
        }
    }

    /// 应用要的权限，没同意过的逐个问用户。
    async fn permit(
        &mut self,
        talk: &mut Talk,
        images: &[Image],
        i: &Run,
    ) -> Result<Result<Permits, String>, Stopped> {
        let mut permits = Permits::default();
        let nets: BTreeSet<_> = images.iter().flat_map(|i| &i.net).cloned().collect();
        let listens: BTreeSet<_> = images.iter().flat_map(|i| &i.listen).cloned().collect();
        for net in nets {
            let to = net.trim_end_matches(":443");
            let to = if to == "*" { "任何网站".to_string() } else { to.to_string() };
            let question = format!("这个软件要连接 {to}，可以吗？");
            if !self.allowed(talk, &format!("net {net}"), &question).await? {
                return Ok(Err(format!("用户不同意连接 {net}。不要再要这个权限，换个做法")));
            }
            permits.net.push(net);
        }
        for listen in listens {
            // 只给本机用的不用问。
            if !local(&listen) {
                let question = format!(
                    "这个软件要在 {listen} 上接受别的电脑的连接，同一个网络里的人都能打开它，可以吗？"
                );
                if !self.allowed(talk, &format!("listen {listen}"), &question).await? {
                    return Ok(Err("用户不同意，改成只在 127.0.0.1 上监听".into()));
                }
            }
            permits.listen.push(listen);
        }
        for image in images {
            for key in &image.keys {
                let Some(want) = i.keys.iter().find(|k| k.name == *key) else {
                    return Ok(Err(format!(
                        "软件要用 key `{key}`：在 run 的 keys 里写明它的 name、host 和 why"
                    )));
                };
                let bound = match self.key(talk, want).await? {
                    Ok(bound) => bound,
                    Err(why) => return Ok(Err(why)),
                };
                let what = format!("key {}={key} {bound}", image.strand);
                let question = format!(
                    "这个软件要用你存的 key「{key}」，用来{}。它只会发给 {}，应用看不到内容。可以吗？",
                    want.why,
                    bound.trim_end_matches(":443"),
                );
                if !self.allowed(talk, &what, &question).await? {
                    return Ok(Err(format!("用户不同意用 key {key}")));
                }
                permits.keys.push((image.strand.clone(), key.clone()));
            }
        }
        for (strand, need) in folders::wanted(images).into_iter().filter(|(_, n)| n.is_program()) {
            // `git`、`History.git`、`photos.History.git` 都行。
            let full = format!(".{strand}.{}", need.key);
            let mine = |p: &&ProgramWanted| full.ends_with(&format!(".{}", p.need));
            let Some(want) = i.programs.iter().find(mine) else {
                if need.optional {
                    continue;
                }
                return Ok(Err(format!(
                    "{strand} 的 `need {}` 要一个程序：在 run 的 programs 里写明它的 need、program 和 why",
                    need.key
                )));
            };
            let program = match computer::program(&want.program) {
                Ok(program) => program,
                Err(why) => return Ok(Err(format!("{why}。用户没有装的话，告诉他要先装好"))),
            };
            let question = format!(
                "这个软件要运行 {}，用来{}。它运行起来有你自己的权限，可以吗？",
                program.display(),
                want.why
            );
            let what = format!("program {strand}.{} {}", need.key, program.display());
            if !self.allowed(talk, &what, &question).await? {
                return Ok(Err(format!("用户不同意运行 {}。换个做法", program.display())));
            }
            permits.programs.push(Grant { strand, key: need.key, what: Given::Program { program } });
        }
        for b in &i.background {
            permits.background.push((b.strand.clone(), b.tool.clone()));
        }
        Ok(Ok(permits))
    }

    async fn allowed(
        &mut self,
        talk: &mut Talk,
        what: &str,
        question: &str,
    ) -> Result<bool, Stopped> {
        if self.memory.allowed.iter().any(|a| a == what) {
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
            self.memory.allowed.push(what.into());
            if let Some(app) = &self.app {
                let _ = self.memory.save(&app.name);
            }
        }
        Ok(yes)
    }

    /// 应用要用的 key 存了没有。没存就给用户一条命令，等他存好。返回它绑定的地址。
    pub(super) async fn key(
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
                "要用一个 key，用来{}，还没有存。在终端里运行下面这条命令，\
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
}

/// 用户自己的那一份：真的数据，他选的文件夹。
fn own_space(app: &str) -> Space {
    Space { app: app.into(), state: data(app), trial: false }
}

/// 只在这台电脑里监听。
fn local(listen: &str) -> bool {
    ["127.0.0.1:", "localhost:", "[::1]:"].iter().any(|p| listen.starts_with(p))
}

/// 同意过的权限里，这些镜像用得到的。
fn narrow(given: &Permits, images: &[Image]) -> Permits {
    let mut p = given.clone();
    p.net.retain(|n| images.iter().any(|i| i.net.contains(n)));
    p.listen.retain(|l| images.iter().any(|i| i.listen.contains(l)));
    p.keys.retain(|(s, k)| images.iter().any(|i| i.strand == *s && i.keys.contains(k)));
    p.background.retain(|(s, _)| images.iter().any(|i| i.strand == *s));
    p.programs.retain(|g| images.iter().any(|i| i.strand == g.strand && i.needs.iter().any(|n| n.key == g.key)));
    p
}

/// 草稿写成给人看的样子：一行一项。
pub(super) fn plain(value: &Value) -> String {
    match value {
        Value::Object(fields) => {
            fields.iter().map(|(k, v)| format!("{k}：{}\n", plain(v))).collect::<String>()
        }
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

#[cfg(windows)]
fn set_icon(exe: &Path, title: &str) -> Result<(), String> {
    crate::win::icon::set(exe, title)
}

#[cfg(not(windows))]
fn set_icon(_: &Path, _: &str) -> Result<(), String> {
    Ok(())
}
