//! 源码位置表：机器码的哪一段来自哪个文件的哪一行。格式见 [`x_abi::v6::LINES`]。
use super::*;
use cranelift_codegen::ir::SourceLoc;

/// 一个函数用到的位置。编号交给 Cranelift 带到机器码里。
#[derive(Default)]
pub(super) struct Places {
    list: Vec<(u32, u32)>,
    ids: HashMap<(u32, u32), u32>,
}
impl Places {
    pub(super) fn id(&mut self, file: u32, line: u32) -> SourceLoc {
        let next = self.list.len() as u32;
        let id = *self.ids.entry((file, line)).or_insert(next);
        if id == next {
            self.list.push((file, line));
        }
        SourceLoc::new(id)
    }
    fn get(&self, loc: SourceLoc) -> Option<(u32, u32)> {
        self.list.get(loc.bits() as usize).copied()
    }
}

#[derive(Default)]
pub(super) struct Table {
    /// 函数和它那一段在 `runs` 里的开头。
    funcs: Vec<(FuncId, u32)>,
    runs: Vec<u8>,
}
impl Table {
    /// 记下刚编译好的函数。没有位置的函数不占地方。
    pub(super) fn add(
        &mut self,
        id: FuncId,
        places: &Places,
        ctx: &cranelift_codegen::Context,
    ) -> Result<()> {
        if places.list.is_empty() {
            return Ok(());
        }
        let code = ctx
            .compiled_code()
            .context("the function is not compiled yet")?;
        let start = u32::try_from(self.runs.len())?;
        let mut last = Run::default();
        for s in code.buffer.get_srclocs_sorted() {
            // 夹在中间、没有登记的一小段不知道来自哪里。
            let end = last.end;
            if s.start > end {
                self.put(&mut last, end, None);
            }
            self.put(&mut last, s.start, places.get(s.loc));
            last.end = s.end;
        }
        let end = last.end;
        self.put(&mut last, end, None);
        self.funcs.push((id, start));
        Ok(())
    }
    /// 从 `at` 开始换成 `place`。和前面一样时不写。
    fn put(&mut self, last: &mut Run, at: u32, place: Option<(u32, u32)>) {
        if last.place == place {
            return;
        }
        let step = u64::from(at - last.at) << 1;
        leb(&mut self.runs, step | u64::from(place.is_some()));
        if let Some((file, line)) = place {
            let by = i64::from(line) - i64::from(last.line);
            let by = ((by << 1) ^ (by >> 63)) as u64;
            leb(&mut self.runs, (by << 1) | u64::from(file != last.file));
            if file != last.file {
                leb(&mut self.runs, file.into())
            }
            (last.file, last.line) = (file, line);
        }
        (last.at, last.place) = (at, place);
    }
    pub(super) fn row(self, unit: &x::Unit) -> Result<Option<x_link::Row>> {
        if self.funcs.is_empty() {
            return Ok(None);
        }
        let head = 8 + 12 * self.funcs.len();
        let mut data = vec![0; head];
        data[..4].copy_from_slice(&u32::try_from(self.funcs.len())?.to_le_bytes());
        for (i, (_, at)) in self.funcs.iter().enumerate() {
            let p = 8 + 8 * self.funcs.len() + 4 * i;
            data[p..p + 4].copy_from_slice(&u32::try_from(head + *at as usize)?.to_le_bytes());
        }
        data.extend(self.runs);
        let paths: Vec<_> = unit.sources.iter().map(|s| s.path.as_str()).collect();
        Ok(Some(x_link::Row {
            kind: x_abi::v6::LINES,
            key: paths.join("\n"),
            data,
            functions: self
                .funcs
                .iter()
                .enumerate()
                .map(|(i, (id, _))| (8 + 8 * i, *id))
                .collect(),
            ..Default::default()
        }))
    }
}

/// 写到哪里了。
#[derive(Default)]
struct Run {
    at: u32,
    end: u32,
    file: u32,
    line: u32,
    place: Option<(u32, u32)>,
}

fn leb(out: &mut Vec<u8>, mut n: u64) {
    while n >= 0x80 {
        out.push(n as u8 | 0x80);
        n >>= 7;
    }
    out.push(n as u8);
}
