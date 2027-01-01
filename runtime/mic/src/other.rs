//! 还不支持的系统。
pub enum Capture {}

impl Capture {
    pub fn start(_longest: usize) -> Result<Self, String> {
        Err("recording is not supported on this system yet".into())
    }
    pub fn level(&self) -> f32 {
        match *self {}
    }
    pub fn finish(self) -> Result<Vec<i16>, String> {
        match self {}
    }
}
