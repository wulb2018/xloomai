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
    let bad = || format!("a version must be three decimal numbers in normal form, got {s:?}");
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
        serde_json::from_str(request).map_err(|e| format!("the system package request is malformed: {e}"))?;
    let Object(o): Object<Offer> =
        serde_json::from_str(offer).map_err(|e| format!("the library manifest is malformed: {e}"))?;
    if signatures.is_empty() || r.version != 1 || o.version != 1 || r.adapter != 1 || o.adapter != 1
    {
        return Err("a function declaration of format 2, a system package and library manifest of version 1, and adapter 1 are needed".into());
    }
    if !label(&r.package)
        || !label(&r.publisher)
        || !label(&r.library)
        || r.publisher != o.publisher
        || r.library != o.library
    {
        return Err("the system package name, publisher or library identity does not match".into());
    }
    if r.target != target.triple() || o.target != r.target {
        return Err("the request, the library and the command line must have the same target".into());
    }
    if !matches!(r.isolation.as_str(), "trusted" | "worker") || o.isolation != r.isolation {
        return Err("the isolation must be given and match exactly".into());
    }
    if r.artifact != o.artifact {
        return Err("the library digest locked in the request differs from the manifest".into());
    }
    if o.artifact.len() != 64
        || !o
            .artifact
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err("artifact must be a SHA-256 of 64 lowercase hexadecimal digits".into());
    }
    let min = version(&r.minimum)?;
    let selected = version(&o.release)?;
    let req = VerReq {
        parts: vec![min.major, min.minor, min.patch],
        text: r.minimum,
    };
    if !req.accepts(selected) {
        return Err(format!("library version {} is not compatible with {}", selected, min));
    }
    if r.imports.len() != signatures.len() || o.exports.len() != signatures.len() {
        return Err("the symbol lists of the request and the library must cover exactly the declaration".into());
    }
    let provided = super::generate(o.api.0, target, "json", None)?;
    if provided != layout {
        return Err("the target layout or function signatures declared by the library differ from the request".into());
    }
    let mut permissions = BTreeSet::new();
    for ((f, i), e) in signatures.iter().zip(&r.imports).zip(&o.exports) {
        if f.name != i.symbol || i.symbol != e.symbol || f.c_type != e.c_type {
            return Err(format!("{}: the symbol order or prototype does not match", f.name));
        }
        if f.x_signature.is_none() || i.lifetime != "call" || e.lifetime != i.lifetime {
            return Err(format!(
                "{}: only borrowing during a synchronous call is supported; callbacks cannot be passed and addresses cannot be stored",
                f.name
            ));
        }
        if !label(&i.permission) || i.permission != e.permission || i.blocking != e.blocking {
            return Err(format!("{}: the permission or blocking agreement does not match", f.name));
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
