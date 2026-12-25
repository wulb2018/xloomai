//! 系统包的离线绑定计划。不打开库，不授予权限。
use super::{identifier, objects, Object, Prototype};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeSet;
use x_pack::{SemVer, VerReq};
use x_xir::c_layout::Target;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    version: u32,
    package: String,
    publisher: String,
    library: String,
    minimum: String,
    artifact: String,
    target: String,
    adapter: u32,
    isolation: String,
    #[serde(deserialize_with = "objects")]
    imports: Vec<Import>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Import {
    symbol: String,
    permission: String,
    blocking: bool,
    lifetime: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Offer {
    version: u32,
    publisher: String,
    library: String,
    release: String,
    api: Object<super::Manifest>,
    target: String,
    adapter: u32,
    isolation: String,
    artifact: String,
    #[serde(deserialize_with = "objects")]
    exports: Vec<Export>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Export {
    symbol: String,
    c_type: String,
    permission: String,
    blocking: bool,
    lifetime: String,
}

fn version(s: &str) -> Result<SemVer, String> {
    let bad = || format!("版本应为规范的三段十进制数，收到 {s:?}");
    let mut parts = s.split('.');
    let mut number = || {
        parts
            .next()
            .and_then(|v| v.parse::<u64>().ok())
            .ok_or_else(bad)
    };
    let v = SemVer {
        major: number()?,
        minor: number()?,
        patch: number()?,
    };
    if v.to_string() != s {
        return Err(bad());
    }
    Ok(v)
}

fn label(s: &str) -> bool {
    !s.is_empty() && s.len() <= 128 && s.split('.').all(identifier)
}

pub(super) fn plan(
    target: Target,
    signatures: &[Prototype<'_>],
    layout: &str,
    request: &str,
    offer: &str,
) -> Result<String, String> {
    let Object(r): Object<Request> =
        serde_json::from_str(request).map_err(|e| format!("系统包请求格式错误，{e}"))?;
    let Object(o): Object<Offer> =
        serde_json::from_str(offer).map_err(|e| format!("库清单格式错误，{e}"))?;
    if signatures.is_empty() || r.version != 1 || o.version != 1 || r.adapter != 1 || o.adapter != 1
    {
        return Err("需要格式 2 的函数、版本 1 的系统包和库清单、适配器 1".into());
    }
    if !label(&r.package)
        || !label(&r.publisher)
        || !label(&r.library)
        || r.publisher != o.publisher
        || r.library != o.library
    {
        return Err("系统包名、发布者或库身份不符".into());
    }
    if r.target != target.triple() || o.target != r.target {
        return Err("请求、库和命令行的目标必须相同".into());
    }
    if !matches!(r.isolation.as_str(), "trusted" | "worker") || o.isolation != r.isolation {
        return Err("隔离方式必须明确且完全匹配".into());
    }
    if r.artifact != o.artifact {
        return Err("请求锁定的库摘要与清单不同".into());
    }
    if o.artifact.len() != 64
        || !o
            .artifact
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err("artifact 必须是 64 位小写十六进制 SHA-256".into());
    }
    let min = version(&r.minimum)?;
    let selected = version(&o.release)?;
    let req = VerReq {
        parts: vec![min.major, min.minor, min.patch],
        text: r.minimum,
    };
    if !req.accepts(selected) {
        return Err(format!("库版本 {} 与 {} 不兼容", selected, min));
    }
    if r.imports.len() != signatures.len() || o.exports.len() != signatures.len() {
        return Err("请求和库的符号清单必须精确覆盖声明".into());
    }
    let provided = super::generate(o.api.0, target, "json", None)?;
    if provided != layout {
        return Err("库声明的目标布局或函数签名与请求不同".into());
    }
    let mut permissions = BTreeSet::new();
    for ((f, i), e) in signatures.iter().zip(&r.imports).zip(&o.exports) {
        if f.name != i.symbol || i.symbol != e.symbol || f.c_type != e.c_type {
            return Err(format!("{}: 符号顺序或原型不匹配", f.name));
        }
        if f.x_signature.is_none() || i.lifetime != "call" || e.lifetime != i.lifetime {
            return Err(format!(
                "{}: 仅支持同步调用期借用，不能传递回调或保留地址",
                f.name
            ));
        }
        if !label(&i.permission) || i.permission != e.permission || i.blocking != e.blocking {
            return Err(format!("{}: 权限或阻塞约定不匹配", f.name));
        }
        permissions.insert(&i.permission);
    }
    let abi: serde_json::Value = serde_json::from_str(layout).map_err(|e| e.to_string())?;
    let result = json!({
        "version":1,"package":r.package,"publisher":r.publisher,"library":r.library,
        "minimum":min.to_string(),"release":selected.to_string(),"artifact":o.artifact,
        "adapter":1,"isolation":r.isolation,"permissions":permissions,"imports":r.imports,
        "abi":abi,"authorized":false
    });
    Ok(format!("{result:#}\n"))
}
