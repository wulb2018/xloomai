//! Live 与 Socket 共享线内配额。资源的持有、代际和关停由宿主资源表管理。
use super::*;
use crate::runtime::resources::{Handle, Managed, Scope, Table};

pub(super) static CONNECTIONS: Table<Connection> = Table::new(64);
pub(super) type Line = Handle<Connection>;
#[derive(Clone, Default)]
pub(in crate::runtime::v5) struct Lines(pub(super) Arc<Scope<Connection>>);

#[derive(PartialEq, Eq)]
pub(super) enum Kind {
    Live,
    Socket,
}

pub(super) enum Connection {
    Live(live::Flow),
    Socket(socket::Socket),
}

impl Managed for Connection {
    type Kind = Kind;

    fn kind(&self) -> Kind {
        match self {
            Self::Live(_) => Kind::Live,
            Self::Socket(_) => Kind::Socket,
        }
    }

    fn stop(&self) {
        match self {
            Self::Live(flow) => flow.stop(),
            Self::Socket(socket) => socket.stop(),
        }
    }
}

/// 等待格恢复前取消时，归还未交付的数据，关闭未交付的连接。
enum Pending {
    Data(Box<dyn FnOnce() + Send>),
    Opened(Arc<Line>),
}
pub(in crate::runtime::v5) struct Receipt(Option<Pending>);
impl Receipt {
    pub(super) fn new(put_back: impl FnOnce() + Send + 'static) -> Self {
        Self(Some(Pending::Data(Box::new(put_back))))
    }
    pub(super) fn opened(line: Arc<Line>) -> Self {
        Self(Some(Pending::Opened(line)))
    }
    /// 只把已消费的数据计入 pay 和分支的 received，打开连接不算读取。
    pub(in crate::runtime::v5) fn accept(mut self) -> bool {
        matches!(self.0.take(), Some(Pending::Data(_)))
    }
}
impl Drop for Receipt {
    fn drop(&mut self) {
        match self.0.take() {
            Some(Pending::Data(put_back)) => put_back(),
            Some(Pending::Opened(line)) => line.close(),
            None => {}
        }
    }
}
