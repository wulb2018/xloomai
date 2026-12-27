//! One request per child. The X strand controls consent, limits and delivery.
//! Keep the Windows PDF filter and renderer out of the desktop process.
use base64::prelude::{Engine, BASE64_STANDARD};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    fs::File,
    io::{self, Read, Write},
    os::windows::fs::{MetadataExt, OpenOptionsExt},
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ,
};
use x_files::objects::Root;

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
        return Err("无效的 PDF 或页码".into());
    }
    // The Windows filter and renderer reopen the path for individual pages.
    // Pin ordinary parents and exclude concurrent replacement or writing.
    let failed = |_| "无法锁定 PDF，请确认路径中没有链接，文件未被写入。";
    let parent = path.parent().ok_or("PDF 缺少父目录。")?;
    let _parents = Root::directory(parent, Default::default())
        .and_then(|dir| dir.working_directory(parent))
        .map_err(|_| "无法锁定 PDF 所在目录。")?;
    let file = File::options()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
        .map_err(failed)?;
    let metadata = file.metadata().map_err(failed)?;
    if !metadata.is_file() || metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err("需要普通 PDF 文件，不能使用链接。".into());
    }
    let first = request.first;
    if request.picture {
        let count = x_pdf::pages(path)?;
        if first > count || request.last - first >= 5 {
            return Err("页码越界".into());
        }
        let mut images = Vec::new();
        let mut bytes = 0;
        for page in first..=request.last.min(count) {
            let data = x_pdf::draw(path, page, 1000)?;
            bytes += data.len();
            if bytes > 600000 {
                return Err("图片过大，请缩小页码范围。".into());
            }
            images.push(BASE64_STANDARD.encode(data));
        }
        return Ok(json!({"images":images,"count":count,"first":first}));
    }
    let pages = x_pdf::text(path)?;
    if first as usize > pages.len() {
        return Err("页码越界".into());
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

pub fn worker() -> io::Result<()> {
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
