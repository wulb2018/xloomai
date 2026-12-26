use super::*;
use crate::{admin::Ledger, MediaBudget, Pixels};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrintState {
    Queued,
    Printing,
    Finished,
    Cancelled,
    Uncertain,
}
/// The spooler is bound to one authenticated actor and one native printer.
/// Operation numbers are scoped by generation. Never switch to a default printer.
pub trait Spooler: Send + Sync {
    fn submit(
        &self,
        generation: i64,
        operation: i64,
        page: Option<(usize, usize)>,
        image: Pixels,
        stop: &dyn Fn() -> bool,
    ) -> io::Result<PrintState>;
    fn status(
        &self,
        generation: i64,
        operation: i64,
        stop: &dyn Fn() -> bool,
    ) -> io::Result<PrintState>;
    fn cancel(
        &self,
        generation: i64,
        operation: i64,
        stop: &dyn Fn() -> bool,
    ) -> io::Result<PrintState>;
}
pub struct Printer {
    pub(crate) bus: Arc<Discovery>,
    pub(crate) device: Device,
    pub(crate) budget: MediaBudget,
    pub(crate) ledger: Arc<Ledger>,
    pub(crate) spooler: Arc<dyn Spooler>,
    pub(crate) owner: OnceLock<crate::runtime::StrandId>,
}
impl Printer {
    pub fn new(
        bus: Arc<Discovery>,
        device: Device,
        budget: MediaBudget,
        ledger: Arc<Ledger>,
        spooler: Arc<dyn Spooler>,
    ) -> io::Result<Self> {
        if device.kind != Kind::Printer || !bus.contains(&device) || !budget.fits(1, 1) {
            return Err(invalid());
        }
        Ok(Self {
            bus,
            device,
            budget,
            ledger,
            spooler,
            owner: OnceLock::new(),
        })
    }
}
