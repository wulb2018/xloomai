//! The desktop may bind the packaged document worker only. Decoding runs
//! independently in x-document, never in the GUI process.
use std::path::Path;

pub fn check_binding(bin: &Path, args: &[String], guarded: bool) -> Result<(), String> {
    const KEY: &str = "xide.Pdf.decoder=";
    if !args.iter().any(|s| s.starts_with(KEY)) {
        return Ok(());
    }
    if let [control, allow, binding, image] = args {
        let worker = bin.join("x-document.exe");
        if guarded
            && control == "--control"
            && allow == "--allow-program"
            && binding.strip_prefix(KEY).map(Path::new) == Some(worker.as_path())
            && (Path::new(image) == bin.join("xide.Pdf.xs")
                || Path::new(image) == bin.join("en/xide.Pdf.xs"))
        {
            return worker
                .is_file()
                .then_some(())
                .ok_or_else(|| x_ide_text::t!("缺少文档组件 x-document.exe，请修复安装。").into());
        }
    }
    Err(x_ide_text::t!("文档程序与本次文件核对或安装目录不符。").into())
}
