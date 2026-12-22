//! 语音输入：录音，发给转写接口，把文字放进输入框，由用户看过再发。

use std::time::Duration;

use reqwest::multipart::{Form, Part};
use serde_json::Value;
use tokio::{
    task::spawn_blocking,
    time::{sleep, Instant},
};

use crate::{
    agent::Talk,
    model::{
        openai::{client, refused, send_failed},
        Failure,
    },
    process,
    settings::{Service, Settings},
    ui::{Action, Command, Event, Mode},
};

/// 一次最多录多久，和 `x_mic` 的上限一样。
const LONGEST: Duration = Duration::from_secs(300);
/// 音量一直不到这么多，就是没有接上，不用发出去识别。
const SILENT: f32 = 0.005;

/// 按下语音按钮以后：录到再按一次为止，识别出来的话放进输入框。
pub async fn listen(talk: &mut Talk) {
    let service = match Settings::load() {
        Ok(Settings { voice: Some(service), .. }) => service,
        Ok(_) => return show_setup(talk, "还没有设置语音识别。"),
        Err(why) => return talk.say(Event::Say(why)),
    };
    // 先看 key 在不在，免得说完了才发现用不了。
    let done = match service.secret() {
        Err(why) => Err(Failure::key(why)),
        Ok(_) => match record(talk).await {
            Ok(Some(sound)) => {
                talk.say(Event::Mode(Mode::Working));
                talk.say(Event::Step("正在听写".into()));
                match talk.or_stop(transcribe(&service, sound)).await {
                    Ok(done) => done.map(Some),
                    Err(_) => Ok(None),
                }
            }
            Ok(None) => Ok(None),
            Err(why) => Err(Failure::new(why)),
        },
    };
    talk.say(Event::Mode(Mode::Idle));
    match done {
        Ok(Some(text)) if text.is_empty() => {
            talk.say(Event::Say("没有听到说话，再试一次。".into()));
        }
        Ok(Some(text)) => talk.say(Event::Input(text)),
        Ok(None) => {}
        Err(failure) if failure.key => show_setup(talk, &format!("{}。", failure.why)),
        Err(failure) => talk.say(Event::Say(format!("没有听写成：{}", failure.why))),
    }
}

/// 录到用户再按一次按钮。用户按 Esc 或关窗口就不要了。
async fn record(talk: &mut Talk) -> Result<Option<Vec<u8>>, String> {
    // 蓝牙耳机要一两秒才打开，放到别的线程，这时按停止才有反应。
    let recording = match talk.or_stop(spawn_blocking(x_mic::start)).await {
        Ok(opened) => opened.map_err(|e| format!("录音出错：{e}"))??,
        Err(_) => return Ok(None),
    };
    talk.say(Event::Mode(Mode::Listening));
    let end = Instant::now() + LONGEST;
    let mut loudest = 0f32;
    loop {
        tokio::select! {
            biased;
            command = talk.hear() => match command {
                None | Some(Command::Stop) => return Ok(None),
                Some(Command::Mic) => break,
                Some(Command::Submit(_) | Command::Answer(..) | Command::Back) => {}
            },
            () = sleep(Duration::from_millis(60)) => {
                if Instant::now() > end {
                    break;
                }
                let level = recording.level();
                loudest = loudest.max(level);
                talk.say(Event::Level(level));
            }
        }
    }
    if loudest < SILENT {
        return Err("一点声音都没有录到。看看麦克风有没有接好；用手机当麦克风的话，看看手机还连着没有".into());
    }
    let done = spawn_blocking(|| recording.finish()).await;
    done.map_err(|e| format!("录音出错：{e}"))?.map(Some)
}

/// 发给 OpenAI 兼容的转写接口。
async fn transcribe(service: &Service, sound: Vec<u8>) -> Result<String, Failure> {
    let part = Part::bytes(sound).file_name("speech.wav");
    let part = part.mime_str("audio/wav").map_err(send_failed)?;
    let form = Form::new().text("model", service.model.clone()).part("file", part);
    let url = format!("{}/audio/transcriptions", service.url);
    let mut request = client()?.post(url).multipart(form);
    let secret = service.secret().map_err(Failure::key)?;
    if let Some(secret) = &secret {
        request = request.bearer_auth(secret.expose());
    }
    let response = request.send().await.map_err(send_failed)?;
    if !response.status().is_success() {
        return Err(refused(response).await);
    }
    let body: Value = response.json().await.map_err(send_failed)?;
    match body["text"].as_str() {
        Some(text) => Ok(text.trim().to_string()),
        None => Err(Failure::new("服务的回答里没有文字")),
    }
}

fn show_setup(talk: &Talk, why: &str) {
    let tool = process::tool("xideset");
    let line = format!("& \"{}\" voice --url https://地址/v1 --model 模型名", tool.display());
    talk.say(Event::Say(format!(
        "{why}要用一个 OpenAI 兼容的语音转写服务，Claude 没有这个功能。\
         把下面命令里的地址和模型名换成你的，在终端（PowerShell）里运行，按提示粘贴 key。\n\n{line}\n\n\
         也可以先点一下输入框，按 Win+H，用 Windows 自带的语音输入。"
    )));
    talk.say(Event::Buttons(vec![("复制命令".into(), Action::Copy(line))]));
}

#[cfg(test)]
mod tests {
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };

    use super::*;
    use crate::settings::Kind;

    async fn answer(status: &'static str, body: &'static str) -> Result<String, Failure> {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/v1", listener.local_addr().unwrap());
        let service =
            Service { kind: Kind::OpenAi, url, model: "w".into(), key: None, effort: None };
        let server = tokio::spawn(async move {
            let (mut s, _) = listener.accept().await.unwrap();
            let mut got = Vec::new();
            // 声音放在最后，收到结尾的分隔线就是收完了。
            while !got.ends_with(b"--\r\n") {
                let mut part = [0; 4096];
                let n = s.read(&mut part).await.unwrap();
                assert!(n > 0, "没有收完");
                got.extend_from_slice(&part[..n]);
            }
            let head = format!("HTTP/1.1 {status}\r\ncontent-length: {}\r\n\r\n", body.len());
            s.write_all((head + body).as_bytes()).await.unwrap();
            String::from_utf8_lossy(&got).into_owned()
        });
        let done = transcribe(&service, b"RIFF-sound".to_vec()).await;
        let got = server.await.unwrap();
        assert!(got.starts_with("POST /v1/audio/transcriptions "));
        assert!(got.contains("name=\"model\"\r\n\r\nw\r\n"));
        assert!(got.contains("filename=\"speech.wav\""));
        assert!(got.contains("RIFF-sound"));
        done
    }

    #[tokio::test]
    async fn transcribes() {
        let done = answer("200 OK", "{\"text\": \" 记一笔午饭 \"}").await;
        assert_eq!(done.unwrap(), "记一笔午饭");
        let body = "{\"error\": {\"message\": \"bad\"}}";
        assert!(answer("401 Unauthorized", body).await.unwrap_err().key);
    }
}
