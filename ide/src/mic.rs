//! 录音。运行时会话在做 `runtime/mic`（coord/051），做好以前先占着同样的接口。

pub struct Recording;

pub fn start() -> Result<Recording, String> {
    Err("录音的部分还没有接上".into())
}

impl Recording {
    pub fn level(&self) -> f32 {
        0.0
    }

    pub fn finish(self) -> Result<Vec<u8>, String> {
        Ok(Vec::new())
    }
}
