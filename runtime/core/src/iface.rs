//! 接口结构指纹的宿主侧：读取线头部的接口描述、校验指纹链、判断兼容并给出诊断。
//!
//! 兼容规则（宽度子类型）：提供方接口 `wide` 能满足消费方接口 `narrow`，当且仅当
//! `wide` 至少有 `narrow` 那么多字段，且两者在 `narrow` 的长度上指纹相同。
//! 指纹里含名义名、主版本和逐字段的名字、类型、偏移、大小，所以：
//! - 名字或主版本不同 → 不兼容（键名冲突）；
//! - 同名同版本但某个字段的类型、偏移、大小不同 → 不兼容（接口漂移）；
//! - 提供方只在末尾多出字段 → 兼容（次版本扩展）。

use std::fmt;
use x_abi::{fp_field, fp_start, Fingerprint, IfaceDesc};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldInfo {
    pub name: String,
    pub ty: String,
    pub offset: usize,
    pub size: usize,
}

impl fmt::Display for FieldInfo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "`{}: {}` (offset {}, {} bytes)",
            self.name, self.ty, self.offset, self.size
        )
    }
}

/// 从线镜像里复制出来的接口描述。复制一份，免得镜像卸载后留下悬垂指针。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IfaceInfo {
    pub name: String,
    pub major: u32,
    pub fields: Vec<FieldInfo>,
    pub chain: Vec<Fingerprint>,
}

impl IfaceInfo {
    /// 读取并校验：指纹链必须能由字段表重新算出来。
    /// 算不出来说明描述损坏，或者生成它的编译器与运行时的指纹算法不一致。
    ///
    /// # Safety
    /// `p` 必须指向有效的 [`IfaceDesc`]（来自已映射的线镜像）。
    pub(crate) unsafe fn read(
        lib: &crate::loader::Image,
        p: *const IfaceDesc,
    ) -> Result<IfaceInfo, String> {
        if p.is_null() {
            return Err("the interface description is empty".into());
        }
        let d = &lib.table(p, 1)?[0];
        if d.len == 0 || d.fields.is_null() || d.chain.is_null() {
            return Err("the interface description has no fields".into());
        }
        let name = lib.text(d.name)?;
        let fields = lib
            .table(d.fields, d.len)?
            .iter()
            .map(|f| {
                Ok(FieldInfo {
                    name: lib.text(f.name)?,
                    ty: lib.text(f.ty)?,
                    offset: f.offset,
                    size: f.size,
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        let chain = lib.table(d.chain, d.len)?.to_vec();
        let info = IfaceInfo {
            name,
            major: d.major,
            fields,
            chain,
        };
        if info.recompute() != info.chain {
            return Err(format!(
                "the fingerprint of interface {} does not match its field table (the description is damaged or uses another fingerprint algorithm)",
                info.title()
            ));
        }
        Ok(info)
    }

    fn recompute(&self) -> Vec<Fingerprint> {
        let mut h = fp_start(&self.name, self.major);
        self.fields
            .iter()
            .map(|f| {
                h = fp_field(h, &f.name, &f.ty, f.offset, f.size);
                Fingerprint::from_u128(h)
            })
            .collect()
    }

    pub fn width(&self) -> usize {
        self.fields.len()
    }

    /// 完整接口的指纹（指纹链的最后一项）。
    pub fn fingerprint(&self) -> Fingerprint {
        *self.chain.last().unwrap()
    }

    /// `x.Counter@1/4`：名义名、主版本、字段数。
    pub fn title(&self) -> String {
        format!("{}@{}/{}", self.name, self.major, self.width())
    }
}

impl fmt::Display for IfaceInfo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let fp = self.fingerprint();
        write!(f, "{} #{:016x}{:016x}", self.title(), fp.hi, fp.lo)
    }
}

/// 提供方接口 `wide` 能否满足消费方接口 `narrow`；不能时说明第一处分歧。
pub fn accepts(wide: &IfaceInfo, narrow: &IfaceInfo) -> Result<(), String> {
    let n = narrow.width();
    if wide.width() >= n && wide.chain[n - 1] == narrow.chain[n - 1] {
        return Ok(());
    }
    if wide.name == narrow.name && wide.major != narrow.major {
        return Err(format!(
            "major versions differ: {} is provided, {} is needed (a new major version is a breaking change; replace the provider and the consumer in one transaction)",
            wide.title(),
            narrow.title()
        ));
    }
    if wide.name != narrow.name {
        return Err(format!(
            "interface names differ: {} is provided, {} is needed (interfaces with the same shape are still different interfaces)",
            wide.title(),
            narrow.title()
        ));
    }
    if let Some(i) = (0..wide.width().min(n)).find(|&i| wide.chain[i] != narrow.chain[i]) {
        return Err(format!(
            "both are {}@{}, but field {} differs: the provider has {}, the consumer needs {} (interface drift)",
            wide.name,
            wide.major,
            i + 1,
            wide.fields[i],
            narrow.fields[i]
        ));
    }
    let missing: Vec<String> = narrow.fields[wide.width()..]
        .iter()
        .map(|f| f.to_string())
        .collect();
    Err(format!(
        "provider {} has only {} fields, the consumer needs {}; missing {}",
        wide.title(),
        wide.width(),
        n,
        missing.join(", ")
    ))
}

/// 把线交来的接口描述的指纹链安全地拷出来（指针无效时返回 None）。
pub fn probe_chain(p: *const IfaceDesc) -> Option<Vec<Fingerprint>> {
    let raw = crate::guard::copy_in(p as usize, std::mem::size_of::<IfaceDesc>())?;
    let d = unsafe { std::ptr::read_unaligned(raw.as_ptr() as *const IfaceDesc) };
    if d.len == 0 || d.len > 4096 {
        return None;
    }
    let bytes =
        crate::guard::copy_in(d.chain as usize, d.len * std::mem::size_of::<Fingerprint>())?;
    Some(
        bytes
            .as_chunks::<16>()
            .0
            .iter()
            .map(|c| Fingerprint {
                lo: u64::from_le_bytes(c[..8].try_into().unwrap()),
                hi: u64::from_le_bytes(c[8..].try_into().unwrap()),
            })
            .collect(),
    )
}

/// 线按 `want` 去读依赖：`want` 必须是声明接口 `declared` 的前缀。
pub fn is_prefix_of(want: &[Fingerprint], declared: &IfaceInfo) -> bool {
    !want.is_empty()
        && want.len() <= declared.width()
        && declared.chain[want.len() - 1] == want[want.len() - 1]
}

/// 线交出的值按 `actual` 接口构造：它必须等于或扩展声明接口 `declared`。
pub fn extends(actual: &[Fingerprint], declared: &IfaceInfo) -> bool {
    let n = declared.width();
    actual.len() >= n && actual[n - 1] == declared.chain[n - 1]
}
