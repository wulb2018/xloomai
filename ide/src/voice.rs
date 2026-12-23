//! 语音输入：录音，发给语音识别的服务，把文字放进输入框，由用户看过再发。

use std::time::Duration;

use base64::prelude::{Engine, BASE64_STANDARD};
use reqwest::{
    multipart::{Form, Part},
    RequestBuilder,
};
use serde_json::{json, Value};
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
    settings::{Hears, Listener, Settings},
    ui::{Action, Command, Event, Mode},
};

/// 音量一直不到这么多，就是没有接上，不用发出去识别。
const SILENT: f32 = 0.005;

/// 按下语音按钮以后：录到再按一次为止，识别出来的话放进输入框。
pub async fn listen(talk: &mut Talk) {
    let listener = match Settings::load().map(|s| s.listener()) {
        Ok(Some(listener)) => listener,
        Ok(None) => return show_setup(talk, "还没有设置语音识别。"),
        Err(why) => return show_setup(talk, &format!("{why}。")),
    };
    // 先看 key 在不在，免得说完了才发现用不了。
    let done = match listener.service.secret() {
        Err(why) => Err(Failure::key(why)),
        Ok(_) => match record(talk, listener.longest).await {
            Ok(Some(sound)) => {
                talk.say(Event::Mode(Mode::Working));
                talk.say(Event::Step("正在听写".into()));
                match talk.or_stop(transcribe(&listener, sound)).await {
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

/// 录到用户再按一次按钮，或者录满。用户按 Esc 或关窗口就不要了。
async fn record(talk: &mut Talk, longest: Duration) -> Result<Option<Vec<u8>>, String> {
    // 蓝牙耳机要一两秒才打开，放到别的线程，这时按停止才有反应。
    let recording = match talk.or_stop(spawn_blocking(x_mic::start)).await {
        Ok(opened) => opened.map_err(|e| format!("录音出错：{e}"))??,
        Err(_) => return Ok(None),
    };
    talk.say(Event::Mode(Mode::Listening));
    let end = Instant::now() + longest;
    let mut loudest = 0f32;
    loop {
        tokio::select! {
            biased;
            command = talk.hear() => match command {
                None | Some(Command::Stop) => return Ok(None),
                Some(Command::Mic) => break,
                Some(other) => talk.note(other),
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

/// 一秒没有声音的录音，用来试服务收不收。
pub(crate) fn silence() -> Vec<u8> {
    const RATE: u32 = 16_000;
    let size = RATE * 2;
    let mut wav = Vec::with_capacity(44 + size as usize);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + size).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    wav.extend_from_slice(&RATE.to_le_bytes());
    wav.extend_from_slice(&(RATE * 2).to_le_bytes());
    wav.extend_from_slice(b"\x02\0\x10\0data");
    wav.extend_from_slice(&size.to_le_bytes());
    wav.resize(44 + size as usize, 0);
    wav
}

fn request(Listener { service, hears, .. }: &Listener, sound: Vec<u8>) -> Result<RequestBuilder, Failure> {
    let http = client()?;
    Ok(match hears {
        Hears::File => {
            let part = Part::bytes(sound).file_name("speech.wav");
            let part = part.mime_str("audio/wav").map_err(send_failed)?;
            let form = Form::new().text("model", service.model.clone()).part("file", part);
            http.post(format!("{}/audio/transcriptions", service.url)).multipart(form)
        }
        Hears::Chat => {
            let sound = format!("data:audio/wav;base64,{}", BASE64_STANDARD.encode(sound));
            let said = json!([{"type": "input_audio", "input_audio": {"data": sound}}]);
            http.post(format!("{}/chat/completions", service.url)).json(&json!({
                "model": service.model, "stream": false,
                "messages": [{"role": "user", "content": said}],
            }))
        }
    })
}

/// 发给语音识别的服务，返回听到的话。
pub(crate) async fn transcribe(listener: &Listener, sound: Vec<u8>) -> Result<String, Failure> {
    let service = &listener.service;
    let mut request = request(listener, sound)?;
    let secret = service.secret().map_err(Failure::key)?;
    if let Some(secret) = &secret {
        request = request.bearer_auth(secret.expose());
    }
    let response = request.send().await.map_err(send_failed)?;
    if !response.status().is_success() {
        return Err(refused(response).await);
    }
    let body: Value = response.json().await.map_err(send_failed)?;
    let text = match listener.hears {
        Hears::File => body["text"].as_str(),
        // 没有听到说话时，内容可能是空的。
        Hears::Chat => match &body["choices"][0]["message"] {
            Value::Object(said) => Some(said.get("content").and_then(Value::as_str).unwrap_or("")),
            _ => None,
        },
    };
    match text {
        Some(text) => Ok(text.trim().to_string()),
        None => Err(Failure::new("服务的回答里没有文字")),
    }
}

fn show_setup(talk: &Talk, why: &str) {
    talk.say(Event::Say(format!(
        "{why}在设置里选一家能识别语音的，填上它的 key，再选一个语音模型。\n\n\
         也可以先点一下输入框，按 Win+H，用 Windows 自带的语音输入。"
    )));
    talk.say(Event::Buttons(vec![("打开设置".into(), Action::Settings)]));
}

#[cfg(test)]
mod tests {
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };

    use super::*;
    use crate::settings::{Kind, Service};

    async fn answer(hears: Hears, status: &'static str, body: &'static str) -> (String, Result<String, Failure>) {
        let port = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/v1", port.local_addr().unwrap());
        let service =
            Service { kind: Kind::OpenAi, url, model: "w".into(), key: None, effort: None };
        let listener = Listener { service, hears, longest: Duration::from_secs(1) };
        let server = tokio::spawn(async move {
            let (mut s, _) = port.accept().await.unwrap();
            let mut got = Vec::new();
            // 收到结尾的分隔线，或者最后一个括号，就是收完了。
            while !got.ends_with(b"--\r\n") && !got.ends_with(b"}") {
                let mut part = [0; 4096];
                let n = s.read(&mut part).await.unwrap();
                assert!(n > 0, "没有收完");
                got.extend_from_slice(&part[..n]);
            }
            let head = format!("HTTP/1.1 {status}\r\ncontent-length: {}\r\n\r\n", body.len());
            s.write_all((head + body).as_bytes()).await.unwrap();
            String::from_utf8_lossy(&got).into_owned()
        });
        let done = transcribe(&listener, b"RIFF-sound".to_vec()).await;
        (server.await.unwrap(), done)
    }

    #[tokio::test]
    async fn transcribes() {
        let (got, done) = answer(Hears::File, "200 OK", "{\"text\": \" 记一笔午饭 \"}").await;
        assert_eq!(done.unwrap(), "记一笔午饭");
        assert!(got.starts_with("POST /v1/audio/transcriptions "));
        assert!(got.contains("name=\"model\"\r\n\r\nw\r\n"));
        assert!(got.contains("filename=\"speech.wav\""));
        assert!(got.contains("RIFF-sound"));
        let body = "{\"error\": {\"message\": \"bad\"}}";
        assert!(answer(Hears::File, "401 Unauthorized", body).await.1.unwrap_err().key);

        let body = "{\"choices\": [{\"message\": {\"content\": \"午饭\"}}]}";
        let (got, done) = answer(Hears::Chat, "200 OK", body).await;
        assert_eq!(done.unwrap(), "午饭");
        assert!(got.starts_with("POST /v1/chat/completions "));
        assert!(got.contains(&BASE64_STANDARD.encode("RIFF-sound")));
        assert!(answer(Hears::Chat, "200 OK", "{}").await.1.is_err());
        assert_eq!(silence().len(), 32_044);
    }
}
