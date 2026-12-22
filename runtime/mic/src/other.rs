//! 还不支持的系统。
pub enum Capture {}

impl Capture {
    pub fn start(_longest: usize) -> Result<Self, String> {
        Err("这个系统上还不能录音".into())
    }
    pub fn level(&self) -> f32 {
        match *self {}
    }
    pub fn finish(self) -> Result<Vec<i16>, String> {
        match self {}
    }
}
