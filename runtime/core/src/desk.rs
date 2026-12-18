//! 草稿台：预览（Preview）、许可（Permit）与提交（commit）。
//!
//! 借鉴 Codex 方案的第三种时间尺度——"用户或策略认可的具体结果"：
//!
//! 1. `preview`：按目录快照句柄执行 offer 的草稿函数。宿主封存三样东西：
//!    草稿字节（用户看到的就是它）、工具的代际号（哪一代代码、绑在哪个提供方上）、
//!    目标修订号（草稿依据的是目标的哪个版本）。草稿阶段没有任何对外效应。
//! 2. `permit`：用户或策略看过这一份草稿后签发的一次性许可。许可只认这一份草稿，
//!    即 `commit(Preview<d>, Permit<d>)`——两份草稿即使形状相同也不能交换许可。
//!    R1 用宿主管理的不可伪造句柄加运行时相等检查实现；类型层面 `Permit` 不能复制。
//! 3. `commit`：在同一处依次检查许可、草稿是否用过、工具代际号，再把**宿主保存的那份草稿**
//!    原样交给目标（目标自己比对修订号）。代码换代、依赖换了、目标被改过，
//!    都显式报告出来，而不会重新计算、更不会拿旧许可去执行新版本的代码。
//!
//! 一份草稿最多提交一次：只要通过了许可检查，无论提交成功、过期还是冲突，草稿都作废
//! （代际号和修订号只会往前走，过期了就永远过期）。

use crate::guard::Fault;
use crate::tools::{CallError, ToolRef, ToolTable};
use std::collections::HashMap;
use std::hash::{BuildHasher, Hasher};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use x_abi::ERR_CONFLICT;

/// 一份封存的草稿。字段只读：提交时用的是宿主保存的副本，改这里的字节没有用。
#[derive(Debug)]
pub struct Preview {
    id: u64,
    tool: ToolRef,
    basis: u64,
    bytes: Vec<u8>,
}

impl Preview {
    pub fn id(&self) -> u64 {
        self.id
    }
    pub fn tool(&self) -> &ToolRef {
        &self.tool
    }
    /// 草稿依据的目标修订号。
    pub fn basis(&self) -> u64 {
        self.basis
    }
    /// 用户看到的结果。
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
}

/// 针对某一份草稿的一次性许可。不能复制；要跨进程传给策略服务时用 [`Permit::token`]。
#[derive(Debug)]
pub struct Permit {
    draft: u64,
    nonce: u64,
}

impl Permit {
    pub fn draft(&self) -> u64 {
        self.draft
    }

    /// 序列化成令牌（例如交给远端的审批服务）。令牌可以被复制，所以宿主侧还要防重放。
    pub fn token(&self) -> String {
        format!("{:x}.{:016x}", self.draft, self.nonce)
    }

    pub fn from_token(s: &str) -> Option<Permit> {
        let (d, n) = s.split_once('.')?;
        Some(Permit {
            draft: u64::from_str_radix(d, 16).ok()?,
            nonce: u64::from_str_radix(n, 16).ok()?,
        })
    }
}

#[derive(Debug, Clone)]
pub enum CommitError {
    /// 没有这份草稿（从未存在、已提交、已作废或已被丢弃）。
    UnknownDraft,
    /// 这份草稿已经签发过许可。
    AlreadyPermitted,
    /// 许可不是给这份草稿的，或者是伪造的。草稿不受影响。
    WrongPermit,
    /// 草稿出自的那一代工具已经不在了：代码换了版本，或它依赖的提供方换了。
    Stale {
        name: String,
        seen: u64,
        current: Option<u64>,
    },
    /// 目标在草稿之后被改过（例如用户编辑了图片）。
    Conflict { basis: u64 },
    /// 提交函数返回了其他错误码。
    Rejected(i64),
    /// 提交时线出故障。
    Fault(Fault),
    /// 其他调用错误（工具已停用等）。
    Call(CallError),
}

impl From<CallError> for CommitError {
    fn from(e: CallError) -> Self {
        match e {
            CallError::Stale {
                name,
                seen,
                current,
            } => CommitError::Stale {
                name,
                seen,
                current,
            },
            CallError::Fault(f) => CommitError::Fault(f),
            other => CommitError::Call(other),
        }
    }
}

struct Record {
    name: String,
    gen: u64,
    basis: u64,
    bytes: Vec<u8>,
    nonce: Option<u64>,
}

/// 草稿台。可以克隆给其他线程使用（与工具表一样）。
pub struct Desk {
    tools: Arc<ToolTable>,
    drafts: Mutex<HashMap<u64, Record>>,
}

impl Desk {
    pub fn new(tools: Arc<ToolTable>) -> Desk {
        Desk {
            tools,
            drafts: Mutex::new(HashMap::new()),
        }
    }

    /// 出一份草稿。
    pub fn preview(&self, tool: &ToolRef, arg: i64) -> Result<Preview, CallError> {
        let (basis, bytes) = self.tools.draft(tool, arg)?;
        // Preview 可跨线程传递。不同运行时的草稿不能因为本地编号相同而互相授权或丢弃。
        static NEXT_DRAFT: AtomicU64 = AtomicU64::new(1);
        let id = NEXT_DRAFT.fetch_add(1, Ordering::Relaxed);
        let mut drafts = self.drafts.lock().unwrap();
        // 顺手清掉已经永远过期的草稿（它们出自的那一代工具已经不在了）。
        drafts.retain(|_, r| self.tools.current_gen(&r.name) == Some(r.gen));
        drafts.insert(
            id,
            Record {
                name: tool.name.clone(),
                gen: tool.gen,
                basis,
                bytes: bytes.clone(),
                nonce: None,
            },
        );
        Ok(Preview {
            id,
            tool: tool.clone(),
            basis,
            bytes,
        })
    }

    /// 为一份草稿签发许可（由用户或策略在看过草稿之后调用）。每份草稿只签发一次。
    pub fn permit(&self, preview: &Preview) -> Result<Permit, CommitError> {
        let mut drafts = self.drafts.lock().unwrap();
        let r = drafts
            .get_mut(&preview.id)
            .ok_or(CommitError::UnknownDraft)?;
        if r.nonce.is_some() {
            return Err(CommitError::AlreadyPermitted);
        }
        let nonce = fresh_nonce();
        r.nonce = Some(nonce);
        Ok(Permit {
            draft: preview.id,
            nonce,
        })
    }

    /// 凭许可提交草稿。成功时返回目标的新修订号。
    pub fn commit(&self, preview: &Preview, permit: Permit) -> Result<i64, CommitError> {
        // 1. 许可必须是这份草稿的、未用过的；通过后草稿立即被认领，不可能再提交第二次。
        let rec = {
            let mut drafts = self.drafts.lock().unwrap();
            let r = drafts.get(&permit.draft).ok_or(CommitError::UnknownDraft)?;
            if permit.draft != preview.id || r.nonce != Some(permit.nonce) {
                return Err(CommitError::WrongPermit);
            }
            drafts.remove(&permit.draft).unwrap()
        };
        // 2. 代际号检查与提交在工具被钉住的同一段里完成（见 ToolTable::apply）；
        // 3. 目标修订号由目标自己原子比对。应用的是宿主封存的字节，不重新计算。
        match self
            .tools
            .apply(&rec.name, rec.gen, rec.basis, &rec.bytes)?
        {
            rev if rev >= 0 => Ok(rev),
            c if c == ERR_CONFLICT as i64 => Err(CommitError::Conflict { basis: rec.basis }),
            other => Err(CommitError::Rejected(other)),
        }
    }

    /// 丢弃一份草稿（例如策略拒绝）。
    pub fn discard(&self, preview: &Preview) {
        self.drafts.lock().unwrap().remove(&preview.id);
    }

    /// 尚未提交、尚未丢弃的草稿数。
    pub fn pending(&self) -> usize {
        self.drafts.lock().unwrap().len()
    }
}

/// 不可预测的随机数（不引入依赖：用标准库每次随机播种的哈希器）。
fn fresh_nonce() -> u64 {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u64(SEQ.fetch_add(1, Ordering::Relaxed));
    h.write_u128(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos(),
    );
    h.finish()
}
