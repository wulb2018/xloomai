//! One PDF request per process. No window, settings or application callbacks.
use base64::prelude::{Engine, BASE64_STANDARD};
use serde::Deserialize;
use serde_json::{json, Value};
use std::io::{self, Read, Write};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    path: String,
    first: u32,
    last: u32,
    picture: bool,
}

fn decode(request: Request) -> Result<Value, String> {
    let path = std::path::Path::new(&request.path);
    if !path.is_absolute()
        || !request.path.to_ascii_lowercase().ends_with(".pdf")
        || request.first == 0
        || request.first > request.last
        || request.last > 1_000_000
    {
        return Err(x_ide_text::t!("无效的 PDF 或页码").into());
    }
    // The Windows filter and renderer reopen the path for individual pages.
    // Pin ordinary parents and exclude concurrent replacement or writing.
    let _pin = x_document::pin_for_read(&request.path)
        .map_err(|_| x_ide_text::t!("无法锁定 PDF，请确认目录和文件没有链接，文件未被写入。"))?;
    let first = request.first;
    if request.picture {
        let count = x_pdf::pages(path)?;
        if first > count || request.last - first >= 5 {
            return Err(x_ide_text::t!("页码越界").into());
        }
        let mut images = Vec::new();
        let mut bytes = 0;
        for page in first..=request.last.min(count) {
            let data = x_pdf::draw(path, page, 1000)?;
            bytes += data.len();
            if bytes > 600000 {
                return Err(x_ide_text::t!("图片过大，请缩小页码范围。").into());
            }
            images.push(BASE64_STANDARD.encode(data));
        }
        return Ok(json!({"images":images,"count":count,"first":first}));
    }
    let pages = x_pdf::text(path)?;
    if first as usize > pages.len() {
        return Err(x_ide_text::t!("页码越界").into());
    }
    let mut selected = Vec::new();
    let mut available = 30000;
    for page in &pages[(first - 1) as usize..pages.len().min(request.last as usize)] {
        if available == 0 {
            break;
        }
        let value: String = page.chars().take(available).collect();
        available -= value.chars().count();
        selected.push(value);
    }
    Ok(json!({"pages":selected,"count":pages.len(),"first":first}))
}

fn worker() -> io::Result<()> {
    const MAX_INPUT: u64 = 64 * 1024;
    let mut input = Vec::new();
    io::stdin().take(MAX_INPUT + 1).read_to_end(&mut input)?;
    if input.len() > MAX_INPUT as usize {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let request = serde_json::from_slice(&input)?;
    let packet = decode(request).unwrap_or_else(|error| json!({"error":error}));
    let reply = serde_json::to_vec(&packet)?;
    if reply.len() > 1024 * 1024 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    io::stdout().lock().write_all(&reply)
}

fn main() -> std::process::ExitCode {
    let mut args = std::env::args_os().skip(1);
    if args.next().as_deref() != Some(std::ffi::OsStr::new("--pdf-decode")) {
        return std::process::ExitCode::FAILURE;
    }
    let lang = match args.next() {
        None => x_ide_text::system(),
        Some(arg) if arg == "zh-CN" => x_ide_text::Lang::Zh,
        Some(arg) if arg == "en" => x_ide_text::Lang::En,
        _ => return std::process::ExitCode::FAILURE,
    };
    x_ide_text::set(lang);
    if args.next().is_some() || worker().is_err() {
        return std::process::ExitCode::FAILURE;
    }
    std::process::ExitCode::SUCCESS
}
