//! std.net @1 的 XIR 槽。异步 I/O 只持有复制出的数据，帧和主人不离开调用链。
use super::super::{copy_out, guard, same_layout, Heap};
use super::*;
use x_xir::TypeDecl;

pub(super) fn validate(iface: &IfaceInfo, types: &[TypeDecl]) -> Result<(), String> {
    static ABI: std::sync::OnceLock<x_xir::Unit> = std::sync::OnceLock::new();
    let expected = ABI.get_or_init(|| {
        let (u, d) = x_xir::check(include_str!("layout.xir"));
        assert!(d.is_empty(), "{d:?}");
        u
    });
    let unused: &[_] = match iface.name.as_str() {
        x_xir::NET_HANDLER => &["std.net.NetErr", "std.net.LiveId", "std.net.Opened"],
        x_xir::NET_LIVE => &["std.net.Response"],
        _ => &["std.net.LiveId", "std.net.Opened"],
    };
    same_layout(expected, iface, types, unused)
}

fn word(data: &[u8]) -> usize {
    usize::from_le_bytes(data[..8].try_into().unwrap())
}
fn set(dst: &mut [u8], v: usize) {
    dst[..8].copy_from_slice(&v.to_le_bytes())
}
fn read(p: usize, n: usize) -> Result<Vec<u8>, String> {
    if p == 0 && n != 0 {
        return Err("网络参数为空指针".into());
    }
    guard::copy_in(p, n).ok_or_else(|| "网络参数无法读取".into())
}
fn bytes(d: &[u8], max: usize) -> Result<Vec<u8>, String> {
    let n = word(&d[8..]);
    if n > max {
        return Err("网络字段过长".into());
    }
    read(word(d), n)
}
fn string(d: &[u8]) -> Result<String, String> {
    String::from_utf8(bytes(d, 65536)?).map_err(|_| "网络字段不是 UTF-8".into())
}
fn headers(d: &[u8]) -> Result<Headers, String> {
    if word(d) == 0 {
        return Ok(vec![]);
    }
    let h = read(word(d), 24)?;
    let n = word(&h[8..]);
    if n > 1024 || n > word(&h[16..]) {
        return Err("网络头部数量无效".into());
    }
    read(word(&h), n * 32)?
        .as_chunks::<32>()
        .0
        .iter()
        .map(|b| Ok((string(b)?, string(&b[16..])?)))
        .collect()
}
pub(super) fn request(member: usize, args: usize) -> Result<Request, String> {
    if member == 0 {
        return Ok(Request {
            method: Method::GET,
            url: string(&read(args, 16)?)?,
            headers: vec![],
            body: vec![],
            timeout: Duration::from_secs(30),
        });
    }
    let d = read(args, 56)?;
    let tag = u32::from_le_bytes(d[..4].try_into().unwrap());
    let method = METHODS.get(tag as usize).ok_or("无效的方法")?.clone();
    Ok(Request {
        method,
        url: string(&d[8..])?,
        headers: headers(&d[24..])?,
        body: bytes(&d[32..], 256 << 20)?,
        timeout: Duration::from_nanos((word(&d[48..]) as i64).max(0) as u64),
    })
}
fn store(heap: &Heap, d: &mut [u8], v: &[u8]) -> Result<(), String> {
    if !v.is_empty() {
        let p = heap.alloc(v.len(), 1)?;
        copy_out(p, v)?;
        set(d, p);
        set(&mut d[8..], v.len());
    }
    Ok(())
}
fn put_headers(heap: &Heap, d: &mut [u8], list: &Headers) -> Result<(), String> {
    if list.is_empty() {
        return Ok(());
    }
    let mut fields = vec![0; list.len() * 32];
    for ((k, v), slot) in list.iter().zip(fields.as_chunks_mut::<32>().0) {
        store(heap, slot, k.as_bytes())?;
        store(heap, &mut slot[16..], v.as_bytes())?;
    }
    let data = heap.alloc(fields.len(), 8)?;
    copy_out(data, &fields)?;
    let p = heap.alloc(24, 8)?;
    let mut h = [0; 24];
    set(&mut h, data);
    set(&mut h[8..], list.len());
    set(&mut h[16..], list.len());
    copy_out(p, &h)?;
    set(d, p);
    Ok(())
}
pub(super) fn result(
    heap: &Heap,
    ret: usize,
    res: Result<Response, Failure>,
) -> Result<(), String> {
    let mut out = [0; 40];
    match res {
        Ok(r) => {
            out[8..10].copy_from_slice(&r.status.to_le_bytes());
            put_headers(heap, &mut out[16..], &r.headers)?;
            store(heap, &mut out[24..], &r.body)?;
        }
        Err(e) => put_failure(heap, &mut out, e)?,
    }
    copy_out(ret, &out)
}

/// `Result` 的 `err(NetErr)`，写在开头。
fn put_failure(heap: &Heap, out: &mut [u8], e: Failure) -> Result<(), String> {
    out[0] = 1;
    out[8] = match e {
        Failure::Denied(url) => {
            store(heap, &mut out[16..], url.as_bytes())?;
            0
        }
        Failure::Key { name, .. } => {
            store(heap, &mut out[16..], format!("key {name}").as_bytes())?;
            0
        }
        Failure::Bad(reason) => {
            store(heap, &mut out[16..], reason.as_bytes())?;
            1
        }
        Failure::Dns => 2,
        Failure::Refused => 3,
        Failure::Tls => 4,
        Failure::Timeout => 5,
        Failure::Closed => 6,
        Failure::Large => 7,
        Failure::NotRead => 8,
    };
    Ok(())
}

/// 成功时的内容不比 `NetErr` 大的 `Result`，写成失败。
pub(super) fn refuse(heap: &Heap, ret: usize, e: Failure) -> Result<(), String> {
    let mut out = [0; 32];
    put_failure(heap, &mut out, e)?;
    copy_out(ret, &out)
}

/// 只有一个编号的参数。
pub(super) fn id(args: usize) -> Result<i64, String> {
    Ok(word(&read(args, 8)?) as i64)
}

pub(super) fn opened(
    heap: &Heap,
    ret: usize,
    id: i64,
    status: u16,
    headers: &Headers,
) -> Result<(), String> {
    let mut out = [0; 32];
    set(&mut out[8..], id as usize);
    out[16..18].copy_from_slice(&status.to_le_bytes());
    put_headers(heap, &mut out[24..], headers)?;
    copy_out(ret, &out)
}

/// `ok(some(一块))` 或者 `ok(none)`。
pub(super) fn part(heap: &Heap, ret: usize, part: Option<&[u8]>) -> Result<(), String> {
    let mut out = [0; 32];
    if let Some(part) = part {
        out[8] = 1;
        store(heap, &mut out[16..], part)?;
    }
    copy_out(ret, &out)
}

pub(super) fn encode_request(heap: &Heap, r: Request) -> Result<Vec<u8>, String> {
    let mut d = vec![0; 56];
    d[0] = METHODS
        .iter()
        .position(|m| *m == r.method)
        .ok_or("不支持的方法")? as u8;
    store(heap, &mut d[8..], r.url.as_bytes())?;
    put_headers(heap, &mut d[24..], &r.headers)?;
    store(heap, &mut d[32..], &r.body)?;
    Ok(d)
}
pub(super) fn response(d: &[u8]) -> Result<Response, String> {
    Ok(Response {
        status: u16::from_le_bytes(d[..2].try_into().unwrap()),
        headers: headers(&d[8..])?,
        body: bytes(&d[16..], LIMIT)?,
    })
}
