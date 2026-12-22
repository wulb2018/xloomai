//! 窗口和后台之间传的东西。窗口只管显示和输入，做事的都在后台线程里。

use std::path::PathBuf;

use crate::site::Look;

/// 用户做了什么，窗口发给后台。
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    /// 发出一句话。正在做事时也能发，当作补充。
    Submit(String),
    /// 附上的文件、文件夹和图片，跟着后面那句话一起。
    Files(Vec<PathBuf>),
    /// 停下正在做的事。
    Stop,
    /// 按下语音按钮：没在录就开始，在录就结束并识别。
    Mic,
    /// 回答一个问题：问题的编号，选了第几个按钮。
    Answer(u32, usize),
    /// 退回上一版。
    Back,
}

/// 按下按钮以后做什么。
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    /// 复制一段文字。
    Copy(String),
    /// 用浏览器打开一个地址。
    Open(String),
    /// 打开一个文件夹，或者启动做好的软件。
    Reveal(PathBuf),
    /// 退回上一版。
    Back,
    /// 回答问题：编号，第几个。
    Answer(u32, usize),
}

/// 窗口的状态，决定右边的按钮是什么。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// 空闲：语音按钮。
    Idle,
    /// 正在听：再按一次结束。
    Listening,
    /// 正在做事：停止按钮。
    Working,
}

/// 后台发给窗口的。
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    Mode(Mode),
    /// 正在做的这一步。只显示最新的一条，后面带着用了多久。
    Step(String),
    /// 还是同一步，只换文字，不重新计时。
    Progress(String),
    /// 要让用户看到的一段话，接在已有的后面。
    Say(String),
    /// 清掉已经显示的话和按钮：不是用户说话，是定时的事开始了。
    Clear,
    /// 计划：一行一步。空的就不显示。
    Plan(String),
    /// 换掉显示的按钮。
    Buttons(Vec<(String, Action)>),
    /// 把识别出来的话放进输入框，由用户确认以后再发。
    Input(String),
    /// 麦克风的音量，0.0 到 1.0。
    Level(f32),
    /// 有要紧的话，收起来的小窗口要打开。
    Show,
    /// 应用换了新版本，窗口的样子从哪个变成哪个。
    Look(Box<(Look, Look)>),
    /// 应用已经打开，IDE 关掉自己。
    Quit,
}
