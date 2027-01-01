use super::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

pub(crate) const HELLO: u8 = 1;
pub(crate) const READY: u8 = 2;
pub(crate) const REJECT: u8 = 3;
pub(crate) const CALL: u8 = 4;
pub(crate) const RETURN: u8 = 5;
pub(crate) const FAIL: u8 = 6;
pub(crate) const CANCEL: u8 = 7;
pub(crate) const PING: u8 = 8;
pub(crate) const PONG: u8 = 9;

pub(crate) struct Frame {
    pub kind: u8,
    pub id: u64,
    pub member: u32,
    pub data: Vec<u8>,
}
impl Frame {
    pub fn new(kind: u8, id: u64, data: Vec<u8>) -> Self {
        Self {
            kind,
            id,
            member: 0,
            data,
        }
    }
    pub fn error(kind: u8, id: u64, mut msg: String) -> Self {
        if msg.len() > 4096 {
            msg.truncate(msg.floor_char_boundary(4096));
        }
        Self::new(kind, id, msg.into_bytes())
    }
    fn validate(&self, len: usize) -> Result<()> {
        let cap = match self.kind {
            HELLO | READY => 20 + x_xir::wire::MAX_TEXT,
            REJECT | FAIL => 4096,
            CALL | RETURN => MAX_BODY,
            CANCEL | PING | PONG => 0,
            _ => return Err("unknown RPC frame".into()),
        };
        if len > cap
            || (self.kind != CALL && self.member != 0)
            || (self.id != 0) != matches!(self.kind, CALL | RETURN | FAIL | CANCEL)
        {
            return Err("invalid length, number or member in an RPC frame".into());
        }
        Ok(())
    }
    pub async fn send(&self, w: &mut (impl AsyncWrite + Unpin)) -> Result<()> {
        self.validate(self.data.len())?;
        let mut header = [0u8; 24];
        header[..5].copy_from_slice(b"XRPC\x01");
        header[5] = self.kind;
        header[8..16].copy_from_slice(&self.id.to_be_bytes());
        header[16..20].copy_from_slice(&self.member.to_be_bytes());
        header[20..].copy_from_slice(&(self.data.len() as u32).to_be_bytes());
        for mut bytes in [header.as_slice(), self.data.as_slice()] {
            while !bytes.is_empty() {
                let n = timeout(TIMEOUT, w.write(bytes))
                    .await
                    .map_err(|_| "sending over RPC timed out")?
                    .map_err(err)?;
                if n == 0 {
                    return Err("sending over RPC was interrupted".into());
                }
                bytes = &bytes[n..];
            }
        }
        timeout(TIMEOUT, w.flush())
            .await
            .map_err(|_| "flushing RPC timed out")?
            .map_err(err)
    }
    pub async fn read(r: &mut (impl AsyncRead + Unpin)) -> Result<Self> {
        let mut h = [0; 24];
        fill(r, &mut h).await?;
        if &h[..5] != b"XRPC\x01" || h[6..8] != [0, 0] {
            return Err("the RPC frame header or version is not compatible".into());
        }
        let mut f = Self::new(
            h[5],
            u64::from_be_bytes(h[8..16].try_into().unwrap()),
            Vec::new(),
        );
        f.member = u32::from_be_bytes(h[16..20].try_into().unwrap());
        let len = u32::from_be_bytes(h[20..24].try_into().unwrap()) as usize;
        f.validate(len)?;
        f.data.resize(len, 0);
        fill(r, &mut f.data).await?;
        if matches!(f.kind, FAIL | REJECT) {
            std::str::from_utf8(&f.data).map_err(err)?;
        }
        Ok(f)
    }
}

use x_xir::wire::{compatible, Decl};
async fn fill(r: &mut (impl AsyncRead + Unpin), mut buf: &mut [u8]) -> Result<()> {
    while !buf.is_empty() {
        let n = timeout(TIMEOUT, r.read(buf))
            .await
            .map_err(|_| "the RPC heartbeat or receive timed out")?
            .map_err(err)?;
        if n == 0 {
            return Err("the other side closed the RPC connection".into());
        }
        buf = &mut buf[n..];
    }
    Ok(())
}
impl Interface {
    pub fn new(decl: Decl) -> Result<Self> {
        let decl = Decl::parse(&decl.text())?;
        let mut h = x_abi::fp_start(&decl.iface.name, decl.iface.major);
        let chain = decl
            .iface
            .abi_fields()
            .into_iter()
            .map(|f| {
                h = x_abi::fp_field(h, &f.name, &f.ty, f.offset, f.size);
                Fingerprint::from_u128(h)
            })
            .collect();
        Ok(Self { decl, chain })
    }
    pub fn declaration(&self) -> &Decl {
        &self.decl
    }
    pub fn fingerprints(&self) -> &[Fingerprint] {
        &self.chain
    }
    pub(crate) fn hello(&self, width: usize) -> Result<Vec<u8>> {
        if width < 2 || width > self.chain.len() {
            return Err("the widths of the RPC interfaces are not compatible".into());
        }
        let fp = self.chain[width - 1];
        let mut b = Vec::new();
        b.extend((width as u32).to_be_bytes());
        b.extend(fp.lo.to_be_bytes());
        b.extend(fp.hi.to_be_bytes());
        b.extend(self.decl.text().as_bytes());
        Ok(b)
    }
    pub(crate) fn accept(&self, f: &Frame) -> Result<Decl> {
        let b = &f.data;
        if !matches!(f.kind, HELLO | READY) || b.len() < 20 {
            return Err("missing RPC handshake".into());
        }
        let width = u32::from_be_bytes(b[..4].try_into().unwrap()) as usize;
        let remote = Decl::parse(std::str::from_utf8(&b[20..]).map_err(err)?)?;
        let (consumer, provider) = if f.kind == HELLO {
            (&remote, &self.decl)
        } else {
            (&self.decl, &remote)
        };
        compatible(consumer, provider)?;
        if width != consumer.iface.members.len() + 1 || self.hello(width)?[..20] != b[..20] {
            return Err("the fingerprints of the RPC interfaces do not match".into());
        }
        Ok(remote)
    }
}
