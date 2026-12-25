//! Application-specific mapping of generated ledger exports.
#[cfg(not(panic = "abort"))]
compile_error!("Use panic=abort at this C boundary");
use std::{cell::RefCell, path::Path};
use x_agent::export::{Contract, Counts, Error, Exports};
thread_local! {static TABLE:RefCell<Exports>=RefCell::default();}

fn enter<T>(f: impl FnOnce(&mut Exports) -> Result<T, Error>) -> Result<T, Error> {
    TABLE
        .try_with(|t| f(&mut *t.try_borrow_mut().map_err(|_| Error::Runtime)?))
        .map_err(|_| Error::Runtime)?
}

// Caller supplies aligned, exclusively writable storage. Only commit success.
unsafe fn output<T>(out: *mut T, f: impl FnOnce(&mut Exports) -> Result<T, Error>) -> i32 {
    if out.is_null() {
        return Error::Null as i32;
    }
    match enter(f) {
        Err(e) => e as i32,
        Ok(value) => {
            unsafe { out.write(value) };
            0
        }
    }
}

#[no_mangle]
pub unsafe extern "C" fn ledger_create(source: u32, out: *mut u64) -> i32 {
    output(out, |t| {
        let (file, approved): (&str, &[u8]) = match source {
            0 => (env!("GOOD"), include_bytes!(env!("GOOD"))),
            1 => (env!("BAD"), include_bytes!(env!("BAD"))),
            _ => return Err(Error::Source),
        };
        t.create(Contract {
            image: Path::new(file),
            approved,
            strand: "state.Ledger",
            version: 1,
            tools: &[("change", "(delta: I64) -> I64"), ("current", "() -> I64")],
        })
    })
}
#[no_mangle]
pub unsafe extern "C" fn ledger_call(handle: u64, op: u32, delta: i64, out: *mut i64) -> i32 {
    output(out, |t| {
        let value = match op {
            1 => t.call(handle, "change", &format!(r#"{{"delta":{delta}}}"#))?,
            2 => t.call(handle, "current", "{}")?,
            _ => return Err(Error::Tool),
        };
        value.as_i64().ok_or(Error::Runtime)
    })
}
#[no_mangle]
pub extern "C" fn ledger_release(handle: u64) -> i32 {
    enter(|t| t.release(handle)).err().map_or(0, |e| e as i32)
}
#[no_mangle]
pub unsafe extern "C" fn ledger_snapshot(out: *mut Counts) -> i32 {
    output(out, |t| Ok(t.counts()))
}
