//! 类型检查留给降级（M3）的结果。
//!
//! 语法树的节点没有编号，所以用节点的地址作键：只要 `World` 还在、语法树没有被改动，地址就不会变。
//! 表里的类型都已经代入了推断的结果；推断不出的部分是 `Ty::Unknown`。

use std::collections::{BTreeSet, HashMap, HashSet};
use x_syntax::ast::{Block, ConstDecl, Expr, Ident, Member, Pattern, Strand};

use crate::check::Site;
use crate::load::FileId;
use crate::ty::{Ty, TypeId};
use crate::undo::ActFields;

/// 语法树节点的地址。
pub type Key = usize;

/// 可以当键的语法树节点。`Box<Expr>` 不实现：它的地址不是节点的地址。
pub trait Node {}

impl Node for Expr {}
impl Node for Ident {}
impl Node for ConstDecl {}
impl Node for Member {}
impl Node for Strand {}
impl Node for Pattern {}
impl Node for Block {}

/// 取一个语法树节点的键。
pub fn key<T: Node>(x: &T) -> Key {
    x as *const T as usize
}

/// 一个可以调用的函数：模块顶层的 `fn` / `act`（含类型上的函数、方法），或者线的 `fn` / `act` / `tool`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FnKey {
    /// 第 `file` 个文件的第 `item` 项。
    Item { file: FileId, item: usize },
    /// 第 `file` 个文件第 `strand` 项（线）的第 `member` 个成员。
    Member { file: FileId, strand: usize, member: usize },
}

/// 调用表达式调用的是什么。
#[derive(Debug, Clone, PartialEq)]
pub enum Callee {
    /// 模块顶层的 `fn` / `act`、类型上的函数、方法：第 `file` 个文件的第 `item` 项。
    /// `targs` 是泛型参数的实际类型，顺序与签名的泛型参数相同（方法先是接收者类型的参数）。
    Item { file: FileId, item: usize, targs: Vec<Ty> },
    /// 线里的 `fn` / `act` / `tool`：成员的序号。
    Member(usize),
    /// 依赖的接口成员：`键.成员(...)`，键是被调用表达式的左边。
    Iface { iface: TypeId, name: String },
    /// 内置方法（types.md 附录 A），接收者是被调用表达式的左边。
    Builtin(String),
    /// 预置函数：`some`、`ok`、`err`、`log`、`fail`、`copy`、`widen`、`narrow`、`round` 等，以及 `Map.new`、`Bytes.of`、`Bytes.join`。
    Prelude(String),
    /// 带数据的分支：`Shape.circle(radius: 1.0)`。
    Variant { ty: TypeId, name: String },
    /// 区分类型包一层：`UserId(7)`。
    Distinct(TypeId),
    /// 测试里用句柄调用工具：`h.工具(...)`，句柄是被调用表达式的左边（testing.md 3.2）。
    Tool { strand: TypeId, name: String },
}

/// 名字（或 `a.b` 链）指的不是局部变量时，指的是什么。
#[derive(Debug, Clone, PartialEq)]
pub enum Ref {
    /// 模块的常量。
    Const { file: FileId, item: usize },
    /// 线的成员：`need`、`var`、`keep`、`const`。
    Member(String),
    /// 不带数据的分支：`Direction.east`。
    Variant { ty: TypeId, name: String },
    /// `none`。
    None,
}

/// `match` 的名字模式是分支还是新绑定。
#[derive(Debug, Clone, PartialEq)]
pub enum PatRef {
    /// 分支。`qual` 是写出的类型（`Shape.circle(...)` 里的 `Shape`）。
    Ctor { qual: Option<TypeId>, name: String },
    Bind,
}

/// 一次类型检查的结果。
#[derive(Debug, Default, Clone)]
pub struct Typed {
    /// 表达式的类型。
    pub types: HashMap<Key, Ty>,
    /// 表达式所在位置期望的类型（只记有期望的地方）。与 `types` 不同时，降级要转换（例如把错误放进并列的错误类型）。
    pub want: HashMap<Key, Ty>,
    /// 调用表达式调用的是什么。
    pub calls: HashMap<Key, Callee>,
    /// 名字、`a.b` 链指的是什么（局部变量、值的字段不记）。
    pub refs: HashMap<Key, Ref>,
    /// 名字模式。
    pub pats: HashMap<Key, PatRef>,
    /// 局部名字（`const`、`var` 的名字）的类型。
    pub binds: HashMap<Key, Ty>,
    /// 会等待的函数（concurrency.md 第 3 节第 5 条，waits.rs）。
    pub may_wait: HashSet<FnKey>,
    /// 修改线的字段的地方：`set` 的目标、调用会修改接收者的方法时的接收者（concurrency.md 7.3）。
    pub field_writes: HashSet<Key>,
    /// 同上，修改局部的 `var` 的地方。
    pub local_writes: HashSet<Key>,
    /// 线的成员执行时可能改到哪些字段，经由调用改的、撤销时改的都算（waits.rs 的 `Changes`）。
    pub changes: HashMap<FnKey, BTreeSet<String>>,
    /// `trial` 块（键是它的块）里可能改到的线的字段，直接改的和经由调用改的都算（waits.rs）。失败时要恢复它们（grammar.md 6.3）。
    pub trial_fields: HashMap<Key, Vec<String>>,
    /// 线的 `fn` 成员里，经 `provide` 交给别的线的（键是成员）。
    pub served: HashSet<Key>,
    /// `many` 的依赖用在哪里（types.md 9.6）：`for f in x` 里的 `x`，和循环里每次用到的 `f` → 依赖的键。
    pub many: HashMap<Key, String>,
    /// 有 `act` 的线（键是线），`x test` 要比较的字段（undo.rs）。
    pub act_fields: HashMap<Key, ActFields>,
    /// 对泛型函数的调用，和泛型函数里的值：按实际类型展开以后再看有没有太大的（check/size.rs）。
    pub sites: Vec<Site>,
}

impl Typed {
    /// 表达式的类型；没有记录时是 `Ty::Unknown`。
    pub fn ty<T: Node>(&self, e: &T) -> Ty {
        self.types.get(&key(e)).cloned().unwrap_or(Ty::Unknown)
    }

    /// 把另一份结果并进来。
    pub fn merge(&mut self, o: Typed) {
        self.types.extend(o.types);
        self.want.extend(o.want);
        self.calls.extend(o.calls);
        self.refs.extend(o.refs);
        self.pats.extend(o.pats);
        self.binds.extend(o.binds);
        self.may_wait.extend(o.may_wait);
        self.field_writes.extend(o.field_writes);
        self.local_writes.extend(o.local_writes);
        self.changes.extend(o.changes);
        self.trial_fields.extend(o.trial_fields);
        self.served.extend(o.served);
        self.many.extend(o.many);
        self.act_fields.extend(o.act_fields);
        self.sites.extend(o.sites);
    }

    /// 对表里的每个类型做一次变换（检查结束时代入推断结果）。
    pub fn map_types(&mut self, f: &impl Fn(&Ty) -> Ty) {
        for t in self.types.values_mut().chain(self.want.values_mut()).chain(self.binds.values_mut()) {
            *t = f(t);
        }
        for c in self.calls.values_mut() {
            if let Callee::Item { targs, .. } = c {
                for t in targs.iter_mut() {
                    *t = f(t);
                }
            }
        }
    }
}
