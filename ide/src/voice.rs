//! 语音输入：录音，发给转写接口，把文字放进输入框。

use crate::{agent::Talk, ui::Event};

/// 录音的部分由运行时会话在做（coord/051）。
pub async fn listen(talk: &mut Talk) {
    talk.say(Event::Say("语音输入还没有接好，先打字。".into()));
}
