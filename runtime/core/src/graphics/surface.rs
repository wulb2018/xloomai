use super::*;
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Size {
    pub width: u32,
    pub height: u32,
    pub scale: u32,
}
impl Size {
    pub fn physical(self, adapter: Adapter) -> io::Result<(usize, usize)> {
        if !(1..=16384).contains(&self.width)
            || !(1..=16384).contains(&self.height)
            || !(250..=8000).contains(&self.scale)
        {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let axis = |v: u32| (v as usize * self.scale as usize).div_ceil(1000);
        let (w, h) = (axis(self.width), axis(self.height));
        if w > adapter.max_pixels / h {
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        Ok((w, h))
    }
}
pub enum Event {
    Resized(Size),
    Key(String, bool),
    Minimized,
    Restored(Size),
    DeviceLost,
    Closed,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Shader {
    Color,
    Textured,
    Installed(i64),
}
pub struct Draw {
    pub layer: i64,
    pub shader: Shader,
    pub depth: bool,
    pub blend: bool,
    pub first: usize,
    pub count: usize,
}
pub struct Texture {
    pub width: usize,
    pub height: usize,
    pub stride: usize,
    pub rgba: Vec<u8>,
}
/// Packed vertices contain five little-endian F32s and four RGBA bytes.
pub struct Frame {
    pub number: i64,
    pub size: Size,
    pub clear: [u8; 4],
    pub vertices: Vec<u8>,
    pub texture: Option<Texture>,
    pub draws: Vec<Draw>,
}
/// One independent surface per open. Driver-specific target, depth and staging
/// memory must also be budgeted before submission, including outstanding work.
pub trait SurfaceFactory: Send + Sync {
    fn adapter(&self) -> Adapter;
    fn open(
        &self,
        title: &str,
        size: Size,
        stop: &dyn Fn() -> bool,
    ) -> io::Result<Box<dyn Surface>>;
}
pub trait Surface: Send {
    fn next(&mut self, wait: Duration, stop: &dyn Fn() -> bool) -> io::Result<Option<Event>>;
    fn allows(&self, _asset: i64) -> bool {
        false
    }
    fn present(&mut self, frame: &Frame, stop: &dyn Fn() -> bool) -> io::Result<()>;
    fn fence(&mut self, number: i64, wait: Duration, stop: &dyn Fn() -> bool) -> io::Result<bool>;
    /// Called off the client thread, with all in-flight frames still retained.
    /// Return only after outstanding work is drained or safely isolated.
    fn drain(&mut self);
}

pub struct Graphics {
    pub(crate) factory: Arc<dyn SurfaceFactory>,
    pub(crate) info: Adapter,
    pub(crate) owner: OnceLock<crate::runtime::StrandId>,
    slots: Arc<tokio::sync::Semaphore>,
}
impl Graphics {
    pub fn new(factory: Arc<dyn SurfaceFactory>, max_surfaces: usize) -> io::Result<Self> {
        let info = factory.adapter();
        if !(1..=64).contains(&max_surfaces)
            || !(1..=67108864).contains(&info.upload_bytes)
            || !(1..=i64::MAX as usize).contains(&info.max_pixels)
        {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        Ok(Self {
            factory,
            info,
            owner: OnceLock::new(),
            slots: Arc::new(tokio::sync::Semaphore::new(max_surfaces)),
        })
    }
    pub(crate) fn reserve(&self) -> io::Result<tokio::sync::OwnedSemaphorePermit> {
        self.slots
            .clone()
            .try_acquire_owned()
            .map_err(|_| io::ErrorKind::ResourceBusy.into())
    }
}
