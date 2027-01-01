//! 线关联的静态占用和宿主回调。可以在 ABI v4 的镜像上附加这些信息。
use crate::{Access, Branch, Effects, Field, GroupError, Owner, StrandId};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::task::{Poll, Waker};
use x_execution::{CallQueue, QueueError};

pub(crate) type Hook = Arc<dyn Fn(&mut Context<'_>) -> Result<(), String> + Send + Sync>;

pub(crate) type ScopeBody =
    Box<dyn FnMut(&mut Context<'_>, &Waker) -> Poll<Result<(), String>> + Send>;

#[derive(Clone)]
pub(crate) struct During {
    pub path: Vec<String>,
    pub start: Arc<dyn Fn() -> ScopeBody + Send + Sync>,
}

#[derive(Clone)]
pub(crate) struct Act {
    pub provider: String,
    pub name: String,
    pub commutes: bool,
}

/// 每次织入、重新激活或事务回滚都复用同一份静态定义。
#[derive(Clone, Default)]
pub struct Plan {
    pub(crate) shared: BTreeMap<String, Arc<crate::runtime::membrane::Binding>>,
    pub(crate) membranes: Vec<crate::runtime::membrane::Port>,
    pub(crate) native: Option<Arc<crate::runtime::v5::Metadata>>,
    pub(crate) fields: Vec<Field>,
    pub(crate) inputs: Vec<Field>,
    pub(crate) acts: Vec<Act>,
    pub(crate) during: Vec<During>,
    pub(crate) weave: Option<Hook>,
}

impl Plan {
    /// 将膜字段作为只读输入绑定，不取得写占用。字段名为 依赖键.字段名。
    pub fn input(mut self, field: Field) -> Self {
        self.inputs.push(field);
        self
    }

    pub fn write(mut self, field: Field) -> Self {
        if !self.fields.iter().any(|f| f.same_location(&field)) {
            self.fields.push(field);
        }
        self
    }

    pub fn act(mut self, provider: &str, name: &str, commutes: bool) -> Self {
        self.acts.push(Act {
            provider: provider.into(),
            name: name.into(),
            commutes,
        });
        self
    }

    pub fn on_weave(
        mut self,
        body: impl Fn(&mut Context<'_>) -> Result<(), String> + Send + Sync + 'static,
    ) -> Self {
        self.weave = Some(Arc::new(body));
        self
    }

    /// 从外到内列出 during 的键。外层先进入，同层按登记顺序进入。
    pub fn during(
        self,
        path: &[&str],
        body: impl Fn(&mut Context<'_>) -> Result<(), String> + Send + Sync + 'static,
    ) -> Self {
        let body = Arc::new(body);
        self.during_steps(path, move || {
            let body = body.clone();
            move |cx, _| Poll::Ready(body(cx))
        })
    }

    /// 每次条件成立时重新创建帧。返回 Pending 前保存当前 Waker，
    /// 或直接 wake_by_ref 让编排线程在下一轮继续。
    pub fn during_steps<F>(
        mut self,
        path: &[&str],
        start: impl Fn() -> F + Send + Sync + 'static,
    ) -> Self
    where
        F: FnMut(&mut Context<'_>, &Waker) -> Poll<Result<(), String>> + Send + 'static,
    {
        self.during.push(During {
            path: path.iter().map(|s| s.to_string()).collect(),
            start: Arc::new(move || Box::new(start())),
        });
        self.during.sort_by_key(|d| d.path.len());
        self
    }

    /// 镜像文件的 SHA-256。
    pub(crate) fn digest(&self) -> &str {
        self.native.as_ref().map_or("", |m| &m.info.digest)
    }

    /// 线里的调用能停下来等，由宿主做的事都要这样。
    pub(crate) fn waits(&self) -> bool {
        let native = self.native.as_ref();
        native.is_some_and(|m| m.info.abi_version == x_abi::v6::VERSION)
    }

    pub(crate) fn membrane(&self, key: &str) -> Option<&crate::runtime::membrane::Port> {
        self.membranes.iter().find(|m| m.key == key)
    }

    pub(crate) fn check(&self) -> Result<(), String> {
        if self
            .during
            .iter()
            .any(|d| d.path.is_empty() || d.path.iter().any(String::is_empty))
        {
            return Err("the dependency path of `during` cannot be empty".into());
        }
        for (i, b) in self.shared.values().enumerate() {
            for other in self.shared.values().take(i) {
                b.check(other, "this strand", "this strand")?
            }
        }
        for (i, f) in self.fields.iter().enumerate() {
            if f.name().is_empty()
                || self.fields[..i]
                    .iter()
                    .any(|other| f.name() == other.name())
            {
                return Err(format!(
                    "a field name is empty or refers to different places: {}",
                    f.name()
                ));
            }
        }
        for (i, act) in self.acts.iter().enumerate() {
            if act.provider.is_empty()
                || act.name.is_empty()
                || self.acts[..i].iter().any(|a| {
                    a.provider == act.provider && a.name == act.name && a.commutes != act.commutes
                })
            {
                return Err(format!(
                    "invalid `act` declaration: {}.{}",
                    act.provider, act.name
                ));
            }
        }
        Ok(())
    }

    pub(crate) fn check_fields(
        &self,
        other: &Plan,
        name: &str,
        holder: &str,
    ) -> Result<(), String> {
        for b in self.shared.values() {
            for c in other.shared.values() {
                b.check(c, name, holder)?
            }
        }
        for f in &self.fields {
            if self.shared.contains_key(f.name()) || other.shared.contains_key(f.name()) {
                continue;
            }
            for g in other.fields.iter().filter(|g| g.name() == f.name()) {
                if f.access() == Access::Exclusive || g.access() == Access::Exclusive {
                    return Err(format!(
                        "X0820: {name} wants to change {}, but {holder} already holds it",
                        f.name()
                    ));
                }
                if !f.same_location(g) {
                    return Err(format!(
                        "overlaid field {} must use one shared place",
                        f.name()
                    ));
                }
            }
        }
        Ok(())
    }
}

/// 一次回调可用的提供方。宿主函数持有执行权直到返回，调用产生的效应归调用方。
pub struct Provider {
    pub(crate) id: StrandId,
    pub(crate) calls: Arc<CallQueue>,
    pub(crate) caller: Arc<CallQueue>,
}

impl Provider {
    pub fn id(&self) -> StrandId {
        self.id
    }

    pub fn call<T>(&self, body: impl FnOnce() -> T) -> Result<T, QueueError> {
        let _turn = self.calls.enter_from(&self.caller, None)?;
        Ok(body())
    }

    pub fn call_in<T>(&self, branch: &Branch, body: impl FnOnce() -> T) -> Result<T, QueueError> {
        let _turn = self.calls.enter_from(&self.caller, Some(branch))?;
        Ok(body())
    }
}

/// 回调期间有效。providers 按 during 路径从外向内排列。
pub struct Context<'a> {
    pub id: StrandId,
    pub providers: &'a [StrandId],
    pub effects: &'a mut Effects,
    pub memory: &'a mut Owner,
    pub temporary: &'a mut Owner,
    pub(crate) weaving: bool,
    pub(crate) ports: &'a BTreeMap<String, Provider>,
    pub(crate) failure: &'a mut Option<String>,
    pub(crate) plan: &'a Plan,
    pub(crate) drift: Arc<dyn Fn(String) + Send + Sync>,
}

impl<'a> Context<'a> {
    /// 可选端口只有在对应的 during 路径内可见。
    pub fn provider(&self, key: &str) -> Option<&'a Provider> {
        self.ports.get(key)
    }

    pub fn fail(&mut self, detail: impl Into<String>) {
        self.failure.get_or_insert(detail.into());
    }

    pub fn write(&mut self, key: &str, bytes: &[u8]) -> Result<(), String> {
        if !self.weaving {
            return Err("`<~` can only be used in the strand body and `during`".into());
        }
        let field = self
            .plan
            .fields
            .iter()
            .find(|f| f.name() == key)
            .ok_or_else(|| format!("no write on {key} was declared"))?;
        let drift = self.drift.clone();
        let key = key.to_owned();
        field.assign(self.effects, bytes, move || drift(key))
    }

    /// 动态 limit 在转换为无符号长度前检查。断线不能被 trial 吞掉。
    pub fn together<T: Send, E: Send>(
        &mut self,
        count: usize,
        limit: Option<i64>,
        run: impl Fn(usize, &Branch) -> Result<T, E> + Sync,
    ) -> Result<Vec<T>, GroupError<E>> {
        if let Some(n) = limit.filter(|n| *n <= 0) {
            self.failure.get_or_insert_with(|| {
                format!("the `limit` of `together` must be positive, found {n}")
            });
            return Err(if n == 0 {
                GroupError::ZeroLimit
            } else {
                GroupError::NegativeLimit(n)
            });
        }
        let result = self.effects.together(count, limit.map(|n| n as usize), run);
        if let Err(GroupError::Failed(reason)) = &result {
            self.fail(reason.clone());
        }
        result
    }

    pub fn trial<T, E>(
        &mut self,
        body: impl FnOnce(&mut Context<'_>) -> Result<T, E>,
    ) -> Result<T, E> {
        self.effects.trial(|effects| {
            body(&mut Context {
                id: self.id,
                providers: self.providers,
                memory: self.memory,
                temporary: self.temporary,
                effects,
                weaving: self.weaving,
                ports: self.ports,
                failure: self.failure,
                plan: self.plan,
                drift: self.drift.clone(),
            })
        })
    }
}
