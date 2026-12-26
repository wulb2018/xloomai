//! Load ALSA only when the host opens an approved PCM endpoint.
use super::*;
use std::ffi::{c_char, c_int, c_long, c_uint, c_ulong, c_void, CString};
pub struct Alsa(CString);
impl Alsa {
    /// The name comes from the trusted host. Never use a page-supplied ALSA configuration.
    pub fn new(name: &str) -> io::Result<Self> {
        if name.is_empty() || name.len() > 256 {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        Ok(Self(CString::new(name)?))
    }
}
type Pcm = *mut c_void;
type Open = unsafe extern "C" fn(*mut Pcm, *const c_char, c_int, c_int) -> c_int;
type Set = unsafe extern "C" fn(Pcm, c_int, c_int, c_uint, c_uint, c_int, c_uint) -> c_int;
type Read = unsafe extern "C" fn(Pcm, *mut c_void, c_ulong) -> c_long;
type Write = unsafe extern "C" fn(Pcm, *const c_void, c_ulong) -> c_long;
type Close = unsafe extern "C" fn(Pcm) -> c_int;
struct Library(*mut c_void);
impl Drop for Library {
    fn drop(&mut self) {
        unsafe {
            libc::dlclose(self.0);
        }
    }
}
struct Handle {
    _lib: Library,
    pcm: Pcm,
    record: bool,
    read: Read,
    write: Write,
    close: Close,
}
// SAFETY: only a single owner may operate on this handle, and it is closed
// before unloading the library. ALSA does not require thread affinity.
unsafe impl Send for Handle {}
impl Device for Alsa {
    fn open(&self, record: bool, rate: u32) -> io::Result<Box<dyn Stream>> {
        if !(8000..=192000).contains(&rate) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        // SAFETY: stable libasound ABI. No pointer into the PCM sample buffers is retained.
        unsafe {
            let lib = Library(libc::dlopen(
                c"libasound.so.2".as_ptr(),
                libc::RTLD_NOW | libc::RTLD_LOCAL,
            ));
            if lib.0.is_null() {
                std::mem::forget(lib);
                return Err(io::ErrorKind::Unsupported.into());
            }
            macro_rules! symbol {
                ($name:expr,$ty:ty) => {{
                    let p = libc::dlsym(lib.0, $name.as_ptr());
                    if p.is_null() {
                        return Err(io::ErrorKind::Unsupported.into());
                    }
                    std::mem::transmute::<*mut c_void, $ty>(p)
                }};
            }
            let open = symbol!(c"snd_pcm_open", Open);
            let set = symbol!(c"snd_pcm_set_params", Set);
            let read = symbol!(c"snd_pcm_readi", Read);
            let write = symbol!(c"snd_pcm_writei", Write);
            let close = symbol!(c"snd_pcm_close", Close);
            let mut pcm = std::ptr::null_mut();
            // playback=0, capture=1, SND_PCM_NONBLOCK=1
            let status = open(&mut pcm, self.0.as_ptr(), record as i32, 1);
            if status < 0 {
                return Err(io::Error::from_raw_os_error(-status));
            }
            let stream = Box::new(Handle {
                _lib: lib,
                pcm,
                record,
                read,
                write,
                close,
            });
            // S16_LE, RW_INTERLEAVED, mono, no automatic rate conversion, 50 ms latency.
            let status = set(pcm, 2, 3, 1, rate, 0, 50000);
            if status < 0 {
                return Err(io::ErrorKind::Unsupported.into());
            }
            Ok(stream)
        }
    }
}
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            (self.close)(self.pcm);
        }
    }
}
fn frames(n: c_long) -> io::Result<usize> {
    if n >= 0 {
        Ok(n as usize)
    } else if n == -(libc::EAGAIN as c_long) {
        Ok(0)
    } else if matches!(
        -n as c_int,
        libc::ENODEV | libc::EPIPE | libc::ESTRPIPE | libc::EIO
    ) {
        Err(io::ErrorKind::NotConnected.into())
    } else {
        Err(io::Error::from_raw_os_error(-n as c_int))
    }
}
impl Stream for Handle {
    fn capture(&mut self) -> io::Result<Option<Vec<i16>>> {
        if !self.record {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let mut data = vec![0i16; 1024];
        let n = frames(unsafe {
            (self.read)(self.pcm, data.as_mut_ptr().cast(), data.len() as c_ulong)
        })?;
        data.truncate(n);
        Ok((n != 0).then_some(data))
    }
    fn play(&mut self, data: &[i16]) -> io::Result<usize> {
        if self.record {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        frames(unsafe { (self.write)(self.pcm, data.as_ptr().cast(), data.len() as c_ulong) })
    }
}
