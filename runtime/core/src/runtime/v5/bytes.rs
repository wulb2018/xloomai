//! 宿主自己提供的接口用的中间格式，同远程调用（remote.md 第 5 节）。`Codec` 按布局读写线的内存，这里读写它的字节。

pub(super) struct Input<'a>(&'a [u8]);
impl<'a> Input<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self(data)
    }
    pub fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (head, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(head)
    }
    pub fn count(&mut self) -> Option<usize> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?) as usize)
    }
    pub fn i64(&mut self) -> Option<i64> {
        Some(i64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }
    pub fn bytes(&mut self) -> Option<Vec<u8>> {
        let n = self.count()?;
        Some(self.take(n)?.into())
    }
    pub fn string(&mut self) -> Option<String> {
        String::from_utf8(self.bytes()?).ok()
    }
    /// 一项一项都是字符串的列表。
    pub fn strings(&mut self) -> Option<Vec<String>> {
        (0..self.count()?).map(|_| self.string()).collect()
    }
    pub fn option(&mut self) -> Option<Option<String>> {
        match self.take(1)? {
            [0] => Some(None),
            _ => self.string().map(Some),
        }
    }
}

#[derive(Default)]
pub(super) struct Output(pub Vec<u8>);
impl Output {
    pub fn u32(&mut self, n: u32) -> &mut Self {
        self.0.extend(n.to_le_bytes());
        self
    }
    pub fn i64(&mut self, n: u64) -> &mut Self {
        self.0.extend(n.to_le_bytes());
        self
    }
    pub fn bytes(&mut self, b: &[u8]) -> &mut Self {
        self.u32(b.len() as u32);
        self.0.extend(b);
        self
    }
    pub fn string(&mut self, s: &str) -> &mut Self {
        self.bytes(s.as_bytes())
    }
    pub fn option<T>(&mut self, v: &Option<T>, put: impl FnOnce(&mut Self, &T)) -> &mut Self {
        self.0.push(v.is_some().into());
        if let Some(v) = v {
            put(self, v)
        }
        self
    }
    /// 记录和分支前面有长度。
    pub fn record(&mut self, put: impl FnOnce(&mut Self)) {
        let at = self.0.len();
        self.u32(0);
        put(self);
        let n = (self.0.len() - at - 4) as u32;
        self.0[at..at + 4].copy_from_slice(&n.to_le_bytes());
    }
    pub fn list<T>(&mut self, all: &[T], put: impl Fn(&mut Self, &T)) -> &mut Self {
        self.u32(all.len() as u32);
        for v in all {
            self.record(|o| put(o, v))
        }
        self
    }
}
