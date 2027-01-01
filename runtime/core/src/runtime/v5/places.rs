//! 断线时说出在哪个文件的哪一行。表在镜像里，平时不读，格式见 [`x_abi::v6::LINES`]。
use super::*;
use std::fmt;

/// 源码里的一行。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    /// 根包的文件是 `./` 加相对包根的路径，依赖的包前面是包名，标准库是 `std/…`（xir.md 13.12）。
    pub file: String,
    pub line: u32,
}
/// `ledger.x:42`，根包的文件不写 `./`。
impl fmt::Display for Place {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let file = self.file.strip_prefix("./").unwrap_or(&self.file);
        write!(f, "{file}:{}", self.line)
    }
}

/// 镜像里的表。地址只在镜像还映射着时有效。
#[derive(Clone)]
pub(super) struct Table {
    files: Vec<String>,
    at: usize,
    len: usize,
    count: usize,
}

impl Table {
    pub(super) fn parse(lib: &Image, r: &abi::Row) -> Result<Self, String> {
        let bad = || "invalid source location table in the image".to_owned();
        let (at, len) = (r.value.ptr as usize, r.value.len);
        let bytes = unsafe { lib.table(r.value.ptr, len)? };
        let count = bytes.first_chunk::<4>().ok_or_else(bad)?;
        let count = u32::from_le_bytes(*count) as usize;
        let head = count.checked_mul(12).and_then(|n| n.checked_add(8));
        if at % 8 != 0 || head.is_none_or(|n| n > len) || count == 0 {
            return Err(bad());
        }
        let table = Self {
            files: lib.text(r.key)?.split('\n').map(str::to_owned).collect(),
            at,
            len,
            count,
        };
        let mut last = head.unwrap();
        for n in 0..count {
            let (code, start) = unsafe { (table.code(n), table.start(n)) };
            if !lib.owns_code(code) || start < last || start > len {
                return Err(bad());
            }
            last = start;
        }
        Ok(table)
    }
    // 下面三个只在镜像还映射着时调用，范围在 `parse` 里检查过。
    unsafe fn code(&self, n: usize) -> usize {
        ((self.at + 8) as *const usize).add(n).read()
    }
    unsafe fn start(&self, n: usize) -> usize {
        ((self.at + 8 + 8 * self.count) as *const u32).add(n).read() as usize
    }
    unsafe fn runs(&self, n: usize) -> &[u8] {
        let end = if n + 1 < self.count {
            self.start(n + 1)
        } else {
            self.len
        };
        let start = self.start(n);
        std::slice::from_raw_parts((self.at + start) as *const u8, end - start)
    }

    fn place(&self, pc: usize) -> Option<Place> {
        let nearest = (0..self.count)
            .filter(|n| unsafe { self.code(*n) } <= pc)
            .max_by_key(|n| unsafe { self.code(*n) })?;
        let (want, mut runs) = unsafe { (pc - self.code(nearest), self.runs(nearest)) };
        let (mut at, mut file, mut line) = (0u64, 0u64, 0i64);
        let mut known = false;
        while !runs.is_empty() {
            let step = leb(&mut runs)?;
            at = at.checked_add(step >> 1)?;
            if at > want as u64 {
                break;
            }
            known = step & 1 != 0;
            if known {
                let n = leb(&mut runs)?;
                let by = n >> 1;
                line = line.checked_add((by >> 1) as i64 ^ -((by & 1) as i64))?;
                if n & 1 != 0 {
                    file = leb(&mut runs)?;
                }
            }
        }
        known.then_some(())?;
        Some(Place {
            file: self.files.get(usize::try_from(file).ok()?)?.clone(),
            line: line.try_into().ok()?,
        })
    }

    /// 从断线的地方往调用者找，取第一个有位置、又不在标准库里的；都在标准库里时取最里面的。
    pub(super) fn find(&self, trace: &[usize]) -> Option<Place> {
        let mut inner = None;
        for place in trace.iter().filter_map(|pc| self.place(*pc)) {
            if !place.file.starts_with("std/") {
                return Some(place);
            }
            inner.get_or_insert(place);
        }
        inner
    }
}

fn leb(from: &mut &[u8]) -> Option<u64> {
    let mut n = 0u64;
    for shift in (0..64).step_by(7) {
        let (byte, rest) = from.split_first()?;
        *from = rest;
        n |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Some(n);
        }
    }
    None
}

impl Runtime {
    /// `reason` 是这根线断线的原因时，它断在哪里。没有位置表的镜像没有。
    pub fn fault_place(&self, id: StrandId, reason: &str) -> Option<Place> {
        let st = self.st();
        let (detail, place) = st.strands.get(&id)?.broke.as_ref()?;
        (detail == reason).then(|| place.clone())
    }
}
