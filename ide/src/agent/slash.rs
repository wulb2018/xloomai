//! 斜杠命令和定时的事。

use super::*;
use crate::{
    settings::{Chosen, Vendor},
    slash::{find, split, Slash},
};

impl Agent {
    /// 用户打的是命令就当场做完，返回 `None`；要交给大模型的返回那句话。
    pub(super) async fn slash(&mut self, talk: &mut Talk, text: String) -> Option<String> {
        let Some((name, rest)) = split(&text) else { return Some(text) };
        let Some(slash) = find(name) else {
            if skills::all().iter().any(|s| s.name == name) {
                return Some(format!("用技能 {name}。{rest}"));
            }
            talk.say(Event::Say(format!("没有 /{name} 这个命令。\n\n{}", crate::slash::hint("/"))));
            return None;
        };
        let mut buttons = Vec::new();
        let said = match slash {
            Slash::Plan if rest.is_empty() => "后面写上要做什么，例如：/计划 加一个统计页".into(),
            Slash::Plan => {
                self.planning = true;
                return Some(rest.to_string());
            }
            Slash::New => {
                self.restart();
                // 应用里会自己接着上次的对话，说了从头开始就不再接。
                chats::forget(self.owner());
                self.handover.clear();
                "好，从头开始。做过的软件和记着的事都还在。".into()
            }
            Slash::Resume => self.continue_last(),
            Slash::Compact => self.compact(talk).await,
            Slash::Undo => {
                let mine = self.is_live();
                if mine && !self.steps.changed {
                    self.back(talk).await;
                    return None;
                }
                match self.app.as_ref().map(App::undo) {
                    None => "还没有做过什么，没有可以撤回的。".into(),
                    Some(Err(why)) => format!("没有撤回：{why}。"),
                    Some(Ok(())) => {
                        self.end_trial().await;
                        self.steps = Steps::default();
                        let news = "用户撤回了上一次改动，源码换回了改之前的样子，以前读过的要重新读。";
                        self.aside.push(news.into());
                        "代码已经换回上一次改动以前的样子。做好的软件没有动，要一起换就说一声。".into()
                    }
                }
            }
            Slash::Free => {
                self.free = !self.free;
                if self.free {
                    "好，这次对话里我直接做，不再一件件问你：看和改文件、运行程序和命令、用外面的工具。\n\n\
                     会删文件、装程序、关机或者可能看到密码的命令还是会问，放密码的地方还是不去。\
                     再打一次 /放手 就恢复，关掉窗口也会恢复。"
                } else {
                    "好，恢复成先问你。"
                }
                .into()
            }
            Slash::Connect => match crate::connect::prepare().and_then(|()| crate::connect::show()) {
                Err(why) => format!("{why}。"),
                Ok(all) => {
                    buttons.push(("打开设置文件夹".to_string(), Action::Reveal(crate::settings::config())));
                    let how = "想接哪个，直接说，例如“接上 GitHub”。也可以自己写进 mcp.json，\
                               格式和 Claude Code 的 .mcp.json 一样。";
                    if all.is_empty() { format!("还没有接别人做的工具。\n\n{how}") } else { format!("{all}\n{how}") }
                }
            },
            Slash::Skills => {
                let list = skills::all();
                let _ = std::fs::create_dir_all(skills::folder());
                buttons.push(("打开技能文件夹".to_string(), Action::Reveal(skills::folder())));
                let how = "技能是写好的做事方法，一个文件夹一个，里面放 SKILL.md，和 Claude Code 的一样，\
                           现成的可以直接放进来。也可以做完一件事以后说“把这个做法存成技能”。";
                let lines: String =
                    list.iter().map(|s| format!("/{}　{}\n", s.name, s.about)).collect();
                if lines.is_empty() { format!("还没有技能。\n\n{how}") } else { format!("{lines}\n{how}") }
            }
            Slash::Timers if self.timers.is_empty() => {
                "还没有定时。说一句“每天九点帮我……”就行，软件开着时才会做。".into()
            }
            Slash::Timers => format!("{}\n\n要去掉哪个，说一声就行。", self.timers.show()),
            Slash::Usage => format!(
                "打开以后问了大模型 {} 次，一共用了约 {} 个 token，重复的部分多半有缓存，便宜很多。\n\
                 现在的对话有 {} 个 token，到 {} 会自动整理。",
                self.spent.0, self.spent.1, self.tokens, MAX_TOKENS
            ),
            Slash::Model => return self.choose_model(talk, rest).await,
            Slash::Settings => {
                talk.say(Event::Settings);
                return None;
            }
            Slash::Help => crate::slash::hint("/"),
        };
        talk.say(Event::Say(said));
        talk.say(Event::Buttons(buttons));
        None
    }

    /// 换大模型：后面写了名字就直接换，没写就列出来选。用户没选、打了一句别的话，返回那句话。
    async fn choose_model(&mut self, talk: &mut Talk, name: &str) -> Option<String> {
        let mut settings = match Settings::load() {
            Ok(settings) if settings.vendors.iter().any(|v| !v.models.is_empty()) => settings,
            Ok(_) => {
                show_setup(talk, "还没有设置大模型。");
                return None;
            }
            Err(why) => {
                show_setup(talk, &format!("{why}。"));
                return None;
            }
        };
        let of = |v: &Vendor| {
            let (id, vendor) = (v.id.clone(), v.name.clone());
            let one = move |m: &String| (Chosen { vendor: id.clone(), model: m.clone() }, vendor.clone());
            v.models.iter().map(one).collect::<Vec<_>>()
        };
        let all: Vec<_> = settings.vendors.iter().flat_map(of).collect();
        let now = all.iter().find(|(c, _)| Some(c) == settings.model.as_ref());
        let others: Vec<_> = all.iter().filter(|(c, _)| Some(c) != settings.model.as_ref()).collect();
        let show = |(c, vendor): &(Chosen, String)| format!("{}（{vendor}）", c.model);
        let now = now.map_or("还没有选用哪个大模型。".into(), |n| format!("现在用的是 {}。", show(n)));
        let say = |text: String, buttons| {
            talk.say(Event::Say(text));
            talk.say(Event::Buttons(buttons));
        };
        let open = ("打开设置".to_string(), Action::Settings);
        let chosen = if !name.is_empty() {
            let same = |full: bool| {
                let name = name.to_lowercase();
                let fits = move |m: &str| if full { m == name } else { m.contains(&name) };
                others.iter().filter(|(c, _)| fits(&c.model.to_lowercase())).copied().collect::<Vec<_>>()
            };
            let mut found = same(true);
            if found.is_empty() {
                found = same(false);
            }
            match found[..] {
                [one] => one,
                [] => {
                    say(format!("{now}\n\n别的模型里没有叫 {name} 的。"), vec![open]);
                    return None;
                }
                _ => {
                    let all: Vec<_> = found.into_iter().map(show).collect();
                    say(format!("叫 {name} 的有几个：{}。名字写全一点。", all.join("、")), vec![open]);
                    return None;
                }
            }
        } else {
            // 按钮太多就看不过来，剩下的在设置里选。
            let few = &others[..others.len().min(6)];
            if few.is_empty() {
                say(now, vec![open]);
                return None;
            }
            let mut names: Vec<_> = few.iter().map(|o| show(o)).collect();
            names.push("不换".into());
            let names: Vec<_> = names.iter().map(String::as_str).collect();
            talk.say(Event::Mode(Mode::Working));
            let text = format!("{now}要换成哪个？换了以后从头开始一个新的对话。");
            let answer = talk.ask(&text, vec![open], &names).await;
            talk.say(Event::Mode(Mode::Idle));
            match answer {
                Ok(Answer::Choice(n)) if n < few.len() => few[n],
                Ok(Answer::Text(text)) => return Some(text),
                _ => return None,
            }
        };
        settings.model = Some(chosen.0.clone());
        let said = match settings.save() {
            Ok(()) => format!("好，换成 {}。下一句从头开始一个新的对话。", show(chosen)),
            Err(why) => format!("{why}。"),
        };
        talk.say(Event::Say(said));
        None
    }

    fn continue_last(&mut self) -> String {
        if self.chat.is_some() {
            return "对话一直接着，直接说就行。".into();
        }
        match Settings::load().map(|s| s.chat()) {
            Ok(Some(service)) => self.use_service(service),
            _ => return "还没有设置大模型。".into(),
        }
        match self.resume(self.owner().to_string().as_str(), true) {
            Some(asked) => format!("接上了。上次你说的是：{asked}"),
            None => "没有能接上的对话。以前做过什么都记着，直接说就行。".into(),
        }
    }

    async fn compact(&mut self, talk: &mut Talk) -> String {
        if self.chat.is_none() {
            return "现在没有对话要整理。".into();
        }
        talk.say(Event::Mode(Mode::Working));
        let done = self.shorten(talk, Vec::new()).await;
        talk.say(Event::Mode(Mode::Idle));
        match done {
            Ok(()) => "整理好了，要紧的都记着，接着说就行。".into(),
            Err(Stopped) => "没有整理，对话还是原来的。".into(),
        }
    }

    /// 后台的命令做完时，大模型已经说完话了：叫它接着做。
    pub(super) async fn on_job(&mut self, talk: &mut Talk, news: Vec<String>) {
        talk.say(Event::Clear);
        talk.say(Event::Show);
        self.handle(talk, format!("（{}）\n看看结果，该接着做的接着做，再告诉用户。", news.join("\n"))).await;
    }

    /// 定的时到了。
    pub(super) async fn on_time(&mut self, talk: &mut Talk, timer: Timer) {
        // 上一次的话清掉，不然看起来像是接着说的。
        talk.say(Event::Clear);
        talk.say(Event::Show);
        let text = format!(
            "（定时的事到点了，原定 {}。用户这时不一定在电脑前面。）\n{}",
            clock::say(timer.next),
            timer.task
        );
        self.handle(talk, text).await;
    }
}
