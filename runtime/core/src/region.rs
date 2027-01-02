//! 线内存区：只增不减的分块 bump 分配器。
//!
//! 线激活时创建，卸载（运行完逆操作）后整块丢弃。线无法单独释放对象，
//! 这是刻意的：线内存的生命周期 = 线的一次激活。

use crate::meter::Meter;
use std::alloc::{alloc, dealloc, Layout};
use std::sync::Arc;

const CHUNK: usize = 16 * 1024;
const CHUNK_ALIGN: usize = 16;

pub struct Region {
    chunks: Vec<(*mut u8, Layout)>,
    cur: usize,
    end: usize,
    reserved: usize,
    live: Arc<Meter>,
}

impl Region {
    /// `live` 是整个运行时的内存区字节计数，用来核对卸载后是否归零。
    pub(crate) fn new(live: Arc<Meter>) -> Self {
        Region {
            chunks: Vec::new(),
            cur: 0,
            end: 0,
            reserved: 0,
            live,
        }
    }

    pub fn alloc(&mut self, size: usize, align: usize) -> *mut u8 {
        self.try_alloc(size, align).unwrap_or(std::ptr::null_mut())
    }

    pub(crate) fn try_alloc(
        &mut self,
        size: usize,
        align: usize,
    ) -> Result<*mut u8, Option<String>> {
        if align == 0 || !align.is_power_of_two() || align > 4096 {
            return Err(None);
        }
        if self.cur != 0 {
            let start = (self.cur + align - 1) & !(align - 1);
            if let Some(stop) = start.checked_add(size) {
                if stop <= self.end {
                    self.cur = stop;
                    return Ok(start as *mut u8);
                }
            }
        }
        let need = match size.checked_add(align) {
            Some(n) => n.max(CHUNK),
            None => return Err(None),
        };
        let layout = match Layout::from_size_align(need, CHUNK_ALIGN.max(align)) {
            Ok(l) => l,
            Err(_) => return Err(None),
        };
        self.live.take(need).map_err(Some)?;
        let base = unsafe { alloc(layout) };
        if base.is_null() {
            self.live.give(need);
            return Err(None);
        }
        self.chunks.push((base, layout));
        self.reserved += need;
        let start = (base as usize + align - 1) & !(align - 1);
        self.cur = start + size;
        self.end = base as usize + need;
        Ok(start as *mut u8)
    }

    pub fn reserved(&self) -> usize {
        self.reserved
    }
}

impl Drop for Region {
    fn drop(&mut self) {
        for (p, layout) in self.chunks.drain(..) {
            unsafe { dealloc(p, layout) };
        }
        self.live.give(self.reserved);
    }
}
