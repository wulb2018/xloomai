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
    // 每种接口用不到的类型。
    let live = ["std.net.LiveId", "std.net.Opened"];
    let socket = ["std.net.SocketId", "std.net.Message"];
    let unused = match iface.name.as_str() {
        x_xir::NET_HANDLER => [&["std.net.NetErr"][..], &live, &socket].concat(),
        x_xir::NET_LIVE => [&["std.net.Response"][..], &socket].concat(),
        x_xir::NET_SOCKET => [&["std.net.Response"][..], &live].concat(),
        _ => [live, socket].concat(),
    };
    same_layout(expected, iface, types, &unused)
}

fn word(data: &[u8]) -> usize {
    usize::from_le_bytes(data[..8].try_into().unwrap())
}
fn set(dst: &mut [u8], v: usize) {
    dst[..8].copy_from_slice(&v.to_le_bytes())
}
fn read(p: usize, n: usize) -> Result<Vec<u8>, String> {
    if p == 0 && n != 0 {
        return Err("a network argument is a null pointer".into());
    }
    guard::copy_in(p, n).ok_or_else(|| "cannot read a network argument".into())
}
fn bytes(d: &[u8], max: usize) -> Result<Vec<u8>, String> {
    let n = word(&d[8..]);
    if n > max {
        return Err("a network field is too long".into());
    }
    read(word(d), n)
}
fn string(d: &[u8]) -> Result<String, String> {
    String::from_utf8(bytes(d, 65536)?).map_err(|_| "a network field is not UTF-8".into())
}
fn headers(d: &[u8]) -> Result<Headers, String> {
    if word(d) == 0 {
        return Ok(vec![]);
    }
    let h = read(word(d), 24)?;
    let n = word(&h[8..]);
    if n > 1024 || n > word(&h[16..]) {
        return Err("invalid number of network headers".into());
    }
    read(word(&h), n * 32)?
        .as_chunks::<32>()
        .0
        .iter()
        .map(|b| Ok((string(b)?, string(&b[16..])?)))
        .collect()
}
pub(super) fn request_url(direct: bool, args: usize) -> Result<String, String> {
    if direct {
        string(&read(args, 16)?)
    } else {
        string(&read(args, 24)?[8..])
    }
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
    let method = METHODS.get(tag as usize).ok_or("invalid method")?.clone();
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

/// 编号和要发的消息。
pub(super) fn outgoing(args: usize) -> Result<(i64, socket::Message), String> {
    let d = read(args, 32)?;
    let body = bytes(&d[16..], 256 << 20)?;
    let message = match u32::from_le_bytes(d[8..12].try_into().unwrap()) {
        0 => socket::Message::Text(
            String::from_utf8(body).map_err(|_| "a network field is not UTF-8")?,
        ),
        1 => socket::Message::Bytes(body),
        _ => return Err("invalid message".into()),
    };
    Ok((word(&d) as i64, message))
}

/// `ok(some(消息))`。
pub(super) fn message(heap: &Heap, ret: usize, m: &socket::Message) -> Result<(), String> {
    let mut out = [0; 40];
    let (tag, body) = match m {
        socket::Message::Text(s) => (0, s.as_bytes()),
        socket::Message::Bytes(b) => (1, &b[..]),
    };
    out[8] = 1;
    out[16] = tag;
    store(heap, &mut out[24..], body)?;
    copy_out(ret, &out)
}

/// `ok(编号)`、`ok(())`、`ok(none)`。
pub(super) fn plain(ret: usize, id: i64) -> Result<(), String> {
    let mut out = [0; 32];
    set(&mut out[8..], id as usize);
    copy_out(ret, &out)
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

/// `ok(some(一块))`。
pub(super) fn part(heap: &Heap, ret: usize, part: &[u8]) -> Result<(), String> {
    let mut out = [0; 32];
    out[8] = 1;
    store(heap, &mut out[16..], part)?;
    copy_out(ret, &out)
}

pub(super) fn encode_request(heap: &Heap, r: Request) -> Result<Vec<u8>, String> {
    let mut d = vec![0; 56];
    d[0] = METHODS
        .iter()
        .position(|m| *m == r.method)
        .ok_or("unsupported method")? as u8;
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
