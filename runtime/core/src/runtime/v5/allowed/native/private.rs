use super::*;
use tokio::sync::Notify;

type Invoke = dyn FnMut(usize, &[u8]) -> Result<Vec<u8>, String> + Send;

/// One trusted, serialized, memory-only service, scoped to a single grant.
/// The first call establishes its caller. Never reuse across reloads.
pub(super) struct Private {
    invoke: Mutex<Option<Box<Invoke>>>,
    lifetime: Mutex<Option<(StrandId, Arc<Notify>)>>,
}

impl NativeAdapter {
    /// Local value interface with private state. The adapter may only change
    /// its own volatile state. No external effects, paths or network access.
    /// Pass an independently reviewed XIR contract and a lazy provider.
    /// The closure must own its resources and release them on Drop.
    pub fn private(
        xir: &str,
        invoke: impl FnMut(usize, &[u8]) -> Result<Vec<u8>, String> + Send + 'static,
    ) -> Result<Self, String> {
        Self::parse(
            xir,
            Handler::Private(Arc::new(Private {
                invoke: Mutex::new(Some(Box::new(invoke))),
                lifetime: Mutex::new(None),
            })),
        )
    }
}

impl Private {
    pub(super) fn attach(self: &Arc<Self>, vm: &Vm, site: &Site) -> Result<(), String> {
        let mut lifetime = self.lifetime.lock().unwrap();
        if let Some((id, _)) = lifetime.as_ref() {
            return if *id == vm.id {
                Ok(())
            } else {
                Err("a private session cannot be passed to another instance".into())
            };
        }
        let release = Arc::new(Notify::new());
        let worker = site
            .gate
            .enter(false, Arc::new(Stop::default()), None)
            .ok_or("the private session grant was revoked")?;
        {
            let mut state = vm.st();
            let caller = state
                .strands
                .get_mut(&vm.id)
                .filter(|s| !s.retired && s.faulted.is_none())
                .ok_or("the caller of the private session is gone")?;
            caller.callbacks.watch(&release);
        }
        *lifetime = Some((vm.id, release.clone()));
        let service = self.clone();
        net::io().spawn(async move {
            worker.stop.until(release.notified()).await;
            net::io().spawn_blocking(move || {
                let provider = service
                    .invoke
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .take();
                drop(provider);
                drop(worker);
            });
        });
        Ok(())
    }

    pub(super) fn invoke(
        &self,
        member: usize,
        data: &[u8],
        turn: &Turn,
    ) -> Result<Vec<u8>, String> {
        let mut slot = self
            .invoke
            .lock()
            .map_err(|_| "the private session stopped unexpectedly")?;
        if turn.stop.stopped() || !turn.accepts(false) {
            return Err("the private session was cancelled".into());
        }
        let result = slot.as_mut().ok_or("the private session is closed")?(member, data);
        if turn.stop.stopped() || result.is_err() {
            let provider = slot.take();
            drop(slot);
            drop(provider);
            self.stop();
        }
        result
    }

    pub(super) fn stop(&self) {
        if let Some((_, notify)) = self.lifetime.lock().unwrap().as_ref() {
            notify.notify_one();
        }
    }
}
