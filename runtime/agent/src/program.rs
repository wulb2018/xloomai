//! 命令行程序的开头（spec/run.md 第 3 节）：一个只收 `List[String]` 的工具，返回值换成退出码。
use crate::codec::{Codec, Signature};
use serde_json::json;
use x_runtime::{Runtime, State, StrandId};
use x_xir::xtype::XType;

/// 程序自己结束时的结果。
#[derive(Debug, PartialEq)]
pub enum Exit {
    /// 退出码。没有写返回类型时是 0，不一定在 0 到 255 之间。
    Code(i64),
    /// 返回了 `err`，内容是错误的文字。
    Failed(String),
}

/// 签名里能不能做开头。返回参数的名字。
fn entry(sig: &Signature) -> Option<&str> {
    let [param] = &sig.fields[..] else {
        return None;
    };
    let named = |t: &XType, want: &[&str]| matches!(t, XType::Named { name, args } if args.is_empty() && want.contains(&name.as_str()));
    let fits = match &sig.result {
        XType::Named { name, args } if name == "Result" => {
            args.len() == 2 && named(&args[0], &["Unit", "I64"])
        }
        t => named(t, &["Unit", "I64"]),
    };
    (param.ty == "List[String]" && fits).then_some(param.name.as_str())
}

/// 运行程序的开头，等它结束。断线、取消、签名不对时是错误。不需要工具说明文件。
pub fn start(rt: &Runtime, id: StrandId, tool: &str, args: &[String]) -> Result<Exit, String> {
    if rt.state(id) != Some(State::Active) {
        return Err("the strand is not active yet".into());
    }
    let info = rt.image_info(id).ok_or("there is no tool metadata")?;
    let sig = info
        .tools
        .get(tool)
        .ok_or_else(|| format!("{} has no tool {tool}", info.strand))?;
    let (unit, diags) = x_xir::check(&info.types);
    if !diags.is_empty() {
        return Err("invalid type table in the image".into());
    }
    let mut layouts = x_xir::xtype::Layouts::new(&unit.types);
    let parsed = Signature::parse(sig, &mut layouts)?;
    let param = entry(&parsed).ok_or_else(|| {
        format!("{}.{tool}{sig} cannot start a program; it needs one parameter of type `List[String]` and must return nothing, `I64`, `Result[Unit, E]` or `Result[I64, E]`", info.strand)
    })?;
    let mut codec = Codec::new(layouts, 64 * 1024 * 1024);
    let input = codec.encode(&parsed, &json!({ (param): args }))?;
    // SAFETY: 参数按这个镜像自己的签名和类型表打包，缓冲区活到结果解码结束。
    let output = unsafe { rt.invoke_tool_within(id, tool, input, parsed.result_size, None) }?;
    codec.exit(&parsed.result, output.bytes())
}
