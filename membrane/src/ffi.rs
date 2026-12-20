//! C ABI。错误文本按调用线程保存，调用方负责不在操作期间关闭句柄。
use crate::Segment;
use std::{
    cell::RefCell,
    ffi::{c_char, CStr, CString},
    ptr, slice,
};
thread_local! {static ERROR:RefCell<CString>=RefCell::new(CString::default());}
fn finish<T>(r: Result<T, String>, bad: T) -> T {
    match r {
        Ok(v) => v,
        Err(e) => {
            ERROR.with(|s| *s.borrow_mut() = CString::new(e.replace('\0', " ")).unwrap());
            bad
        }
    }
}
#[no_mangle]
pub extern "C" fn xm_error() -> *const c_char {
    ERROR.with(|s| s.borrow().as_ptr())
}
unsafe fn name<'a>(s: *const c_char) -> Result<&'a str, String> {
    if s.is_null() {
        return Err("缺少共享区名".into());
    }
    CStr::from_ptr(s)
        .to_str()
        .map_err(|_| "共享区名不是 UTF-8".into())
}
#[no_mangle]
pub unsafe extern "C" fn xm_create(s: *const c_char, n: usize) -> *mut Segment {
    finish(
        name(s)
            .and_then(|s| Segment::create(s, n))
            .map(|m| Box::into_raw(Box::new(m))),
        ptr::null_mut(),
    )
}
#[no_mangle]
pub unsafe extern "C" fn xm_open(s: *const c_char, write: i32) -> *mut Segment {
    finish(
        name(s)
            .and_then(|s| Segment::open(s, write != 0))
            .map(|m| Box::into_raw(Box::new(m))),
        ptr::null_mut(),
    )
}
#[no_mangle]
pub unsafe extern "C" fn xm_close(h: *mut Segment) {
    if !h.is_null() {
        drop(Box::from_raw(h))
    }
}
#[no_mangle]
pub unsafe extern "C" fn xm_size(h: *const Segment) -> usize {
    h.as_ref().map_or(0, Segment::size)
}
unsafe fn check<'a>(
    h: *const Segment,
    off: usize,
    p: *const u8,
    n: usize,
) -> Result<&'a Segment, String> {
    let m = h.as_ref().ok_or("共享区句柄为空")?;
    if p.is_null() && n != 0 {
        return Err("缓冲区为空".into());
    }
    m.check_range(off, n)?;
    Ok(m)
}
#[no_mangle]
pub unsafe extern "C" fn xm_read(h: *const Segment, off: usize, p: *mut u8, n: usize) -> i32 {
    finish(
        check(h, off, p, n)
            .and_then(|m| {
                m.read(
                    off,
                    if n == 0 {
                        &mut []
                    } else {
                        slice::from_raw_parts_mut(p, n)
                    },
                )
            })
            .map(|_| 0),
        -1,
    )
}
#[no_mangle]
pub unsafe extern "C" fn xm_write(h: *const Segment, off: usize, p: *const u8, n: usize) -> i32 {
    finish(
        check(h, off, p, n)
            .and_then(|m| {
                m.write(
                    off,
                    if n == 0 {
                        &[]
                    } else {
                        slice::from_raw_parts(p, n)
                    },
                )
            })
            .map(|_| 0),
        -1,
    )
}
