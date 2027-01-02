//! 模型侧只得到 JSON 值和草稿。许可由宿主针对已展示的一份草稿签发。
mod codec;
pub mod export;
pub mod preview;
pub mod program;
mod resident;
mod schema;
use codec::{Codec, Signature};
pub use resident::{Notice, Resident};
use serde_json::Value;
use std::{collections::BTreeMap, time::Duration};
use x_runtime::{Runtime, State, StoredDraft, StrandId};

/// 与一份已加载的可信镜像绑定。说明文件从织入时的快照读取。
pub struct Tools<'r> {
    rt: &'r Runtime,
    id: StrandId,
    document: Value,
    types: x_xir::TypeTable,
    read_limit: usize,
    tools: BTreeMap<String, (usize, Signature)>,
}

pub enum Response<'r> {
    Value(Value),
    Draft(Draft<'r>),
}
pub struct Draft<'r> {
    rt: &'r Runtime,
    value: Value,
    saved: StoredDraft,
}
/// 不可复制，也不接受调用者替换参数、草稿或线编号。
pub struct Permit<'r>(Draft<'r>);
impl<'r> Draft<'r> {
    pub fn id(&self) -> u64 {
        self.saved.id()
    }
    pub fn value(&self) -> &Value {
        &self.value
    }
    pub fn valid(&self) -> bool {
        self.saved.valid()
    }
    pub fn discard(self) {}
    /// 只能由信任的宿主策略或用户在审阅后调用。
    pub fn permit(self) -> Result<Permit<'r>, String> {
        if !self.valid() {
            return Err("the draft is no longer valid".into());
        }
        Ok(Permit(self))
    }
}
impl Permit<'_> {
    pub fn id(&self) -> u64 {
        self.0.id()
    }
    pub fn commit(self) -> Result<(), String> {
        self.0.saved.apply(self.0.rt)
    }
}
impl<'r> Tools<'r> {
    pub fn bind(rt: &'r Runtime, id: StrandId) -> Result<Self, String> {
        if rt.state(id) != Some(State::Active) {
            return Err("the strand is not active yet".into());
        }
        let info = rt.image_info(id).ok_or("there is no tool metadata")?;
        if let Some(reason) = info.tool_document_error() {
            return Err(reason);
        }
        let document = schema::parse(
            info.tool_document
                .as_deref()
                .ok_or("there is no readable .tools.json")?,
        )?;
        if document["strand"] != info.strand
            || document["version"] != info.version
            || !document["description"].is_string()
        {
            return Err(
                "invalid strand name, major version or description in the tool description".into(),
            );
        }
        let (unit, diags) = x_xir::check(&info.types);
        if !diags.is_empty() || !unit.library || unit.name != info.strand {
            return Err("invalid type table in the image".into());
        }
        let types = x_xir::TypeTable::new(unit.types);
        let mut layouts = types.layouts();
        let mut tools = BTreeMap::new();
        let descriptions = document["tools"]
            .as_array()
            .ok_or("the tool description has no `tools` array")?;
        if descriptions.len() != info.tools.len() {
            return Err("the number of tools does not match".into());
        }
        for (i, tool) in descriptions.iter().enumerate() {
            let name = tool["name"].as_str().ok_or("invalid tool name")?;
            let sig = info
                .tools
                .get(name)
                .ok_or_else(|| format!("the image does not declare {name}"))?;
            let preview = info.previews.contains(name);
            if tool["signature"] != *sig
                || tool["preview"] != preview
                || !tool["description"].is_string()
                || !tool["output_schema"].is_object()
                || !tool["effects"].as_array().is_some_and(|a| {
                    a.iter()
                        .all(|e| e == "fire" || e == "pay" || e == "reweave")
                })
            {
                return Err(format!(
                    "the signature, preview mark or description of tool {name} does not match"
                ));
            }
            let signature = Signature::parse(sig, &mut layouts)?;
            let input = &tool["input_schema"];
            if input["type"] != "object"
                || input["additionalProperties"] != false
                || !input["properties"]
                    .as_object()
                    .is_some_and(|p| signature.matches_properties(p))
                || !input["required"].is_array()
                || preview
                    != matches!(&signature.result,x_xir::xtype::XType::Named{name,..} if name=="Preview")
            {
                return Err(format!(
                    "the arguments or result declared for tool {name} do not match"
                ));
            }
            if tools.insert(name.to_owned(), (i, signature)).is_some() {
                return Err(format!("duplicate tool {name}"));
            }
        }
        Ok(Self {
            rt,
            id,
            document,
            tools,
            types,
            read_limit: 64 * 1024 * 1024,
        })
    }
    /// 控制单次结果解码时复制的字节和 JSON 值节点的合计预算，默认 64 MiB。
    pub fn with_read_limit(mut self, bytes: usize) -> Self {
        self.read_limit = bytes;
        self
    }
    pub fn document(&self) -> &Value {
        &self.document
    }

    /// 工具说明里写的效应，例如 `pay`、`fire`。说明缺失或者读不懂时没有这个工具。
    /// 只给人看，不能拿来判断权限：核对过的说明也只表示和镜像是同一次编译的。
    pub fn effects(document: &str) -> BTreeMap<String, Vec<String>> {
        let document = schema::parse(document).unwrap_or_default();
        let tools = document["tools"].as_array().into_iter().flatten();
        let list = |t: &Value| {
            let effects = t["effects"].as_array().into_iter().flatten();
            effects
                .filter_map(|e| Some(e.as_str()?.to_owned()))
                .collect()
        };
        tools
            .filter_map(|t| Some((t["name"].as_str()?.to_owned(), list(t))))
            .collect()
    }

    /// timeout 只限制生成草稿后等许可和提交的时间。工具体中的 within 由运行时独立计费。
    pub fn call(
        &self,
        name: &str,
        json: &str,
        timeout: Option<Duration>,
    ) -> Result<Response<'r>, String> {
        self.call_within(name, json, timeout, None)
    }
    /// 同 [`Tools::call`]，工具体超过 `limit` 就取消，撤销它的效应。
    pub fn call_within(
        &self,
        name: &str,
        json: &str,
        timeout: Option<Duration>,
        limit: Option<Duration>,
    ) -> Result<Response<'r>, String> {
        let (sig, codec, args) = self.prepare(name, json)?;
        self.execute(name, sig, codec, args, timeout, limit)
    }
    fn prepare(&self, name: &str, json: &str) -> Result<(&Signature, Codec<'_>, Vec<u8>), String> {
        let (index, sig) = self
            .tools
            .get(name)
            .ok_or_else(|| format!("undeclared tool {name}"))?;
        let input = schema::parse(json)?;
        schema::validate(&self.document["tools"][*index]["input_schema"], &input)?;
        let mut codec = Codec::new(self.types.layouts(), self.read_limit);
        let args = codec.encode(sig, &input)?;
        Ok((sig, codec, args))
    }
    fn execute(
        &self,
        name: &str,
        sig: &Signature,
        mut codec: Codec<'_>,
        args: Vec<u8>,
        timeout: Option<Duration>,
        limit: Option<Duration>,
    ) -> Result<Response<'r>, String> {
        // SAFETY: 仅按同一 Runtime 中不可复用的线 id 对应的镜像签名和类型表打包。
        // 所有二级缓冲区活到结果解码结束，若为草稿则连同参数一起转交本代实例。
        let output = unsafe {
            self.rt
                .invoke_tool_within(self.id, name, args, sig.result_size, limit)
        }?;
        let value = codec.read(&sig.result, output.bytes(), 0)?;
        if !output.is_draft() {
            return Ok(Response::Value(value));
        }
        let saved = self.rt.store_draft(output, codec.inputs, timeout)?;
        Ok(Response::Draft(Draft {
            rt: self.rt,
            value,
            saved,
        }))
    }
}

/// 测试宿主复用正式的工具说明、参数限制和 X 值编码。
pub struct TestCodec;
impl x_runtime::TestCodec for TestCodec {
    fn show(&self, types: &[x_xir::TypeDecl], ty: &str, data: &[u8]) -> Result<String, String> {
        Ok(Codec::new(x_xir::xtype::Layouts::new(types), 64 << 20)
            .read(&x_xir::xtype::parse(ty)?, data, 0)?
            .to_string())
    }
    fn validate(&self, rt: &Runtime, id: StrandId, name: &str, data: &[u8]) -> Result<(), String> {
        let tools = Tools::bind(rt, id)?;
        let (index, sig) = tools.tools.get(name).ok_or("missing tool")?;
        let mut codec = Codec::new(tools.types.layouts(), tools.read_limit);
        let mut obj = serde_json::Map::new();
        for field in &sig.fields {
            let v = codec.read(
                &x_xir::xtype::parse(&field.ty)?,
                data.get(field.offset as usize..)
                    .ok_or("the argument slot is too short")?,
                0,
            )?;
            obj.insert(field.name.clone(), v);
        }
        schema::validate(
            &tools.document["tools"][*index]["input_schema"],
            &Value::Object(obj),
        )
    }
    fn json(&self, rt: &Runtime, id: StrandId, name: &str, args: &str) -> (u64, String) {
        let Some(info) = rt.image_info(id) else {
            return (4, "the strand is not active".into());
        };
        if !info.tools.contains_key(name) {
            return (3, String::new());
        }
        if info.previews.contains(name) {
            return (2, "a test cannot call a preview tool".into());
        }
        let tools = match Tools::bind(rt, id) {
            Ok(t) => t,
            Err(e) => return (2, e),
        };
        let (sig, codec, bytes) = match tools.prepare(name, args) {
            Ok(input) => input,
            Err(e) => return (1, e),
        };
        match tools.execute(name, sig, codec, bytes, None, None) {
            Ok(Response::Value(v)) => (0, v.to_string()),
            Ok(Response::Draft(_)) => (2, "preview tool".into()),
            Err(e) => (2, e),
        }
    }
}
