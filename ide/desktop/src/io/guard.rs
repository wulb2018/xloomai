//! Adapt reviewed file operations to the shared document provider.
use super::{Operation, Path, Result, Value};
use serde_json::json;
pub(super) use x_document::{Evidence, Pinned};

pub(super) fn inspect(op: &Operation, bin: &Path) -> Result<Option<Value>> {
    let guarded = op.target.file_guard.is_some();
    if guarded && (op.channel != "local_tool" || !op.target.url.is_empty()) {
        return Err(x_ide_text::t!("文件核对只适用于受管本机工具。").into());
    }
    if op.channel == "local_tool" && op.start {
        crate::pdf::check_binding(bin, &op.target.args, guarded)?;
    }
    if !matches!(op.channel.as_str(), "file_metadata" | "file_slot") {
        return Ok(None);
    }
    if !op.start || !op.finish || !op.read || !op.credential.is_empty() {
        return Err(x_ide_text::t!("文件核对参数无效。").into());
    }
    let stamp = x_document::observe(&op.write, op.channel == "file_slot")?;
    Ok(Some(json!({"stamp":stamp})))
}
