//! Diagnostic only. The trusted parent owns a single interactive portal session.
//! Protocol: one X request, one byte D (user cancel), E (failure) or P + RGBA,
//! followed by pipe EOF on revocation. No image bytes are printed.
use serde_json::json;
use std::{
    io::{self, Read, Write},
    path::Path,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc, Arc,
    },
    time::{Duration, Instant},
};
use x_agent::{Response, Tools};
use x_runtime::{
    CaptureTarget, Captured, Consent, MediaBudget, MediaOutput, MediaPortal, Pixels, Runtime,
};

struct Window {
    calls: AtomicUsize,
    valid: Arc<AtomicBool>,
    approved_mode: bool,
}

impl MediaPortal for Window {
    fn capture(
        &self,
        request: &Consent,
        budget: MediaBudget,
        stopped: &dyn Fn() -> bool,
    ) -> io::Result<Captured> {
        if self.calls.fetch_add(1, Ordering::SeqCst) != 0
            || request.generation != 1
            || request.operation != 1
            || request.target != CaptureTarget::Desktop(b"swatch".to_vec())
            || budget.bytes != 4
            || budget.pixels != 1
            || stopped()
        {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        println!("REQUEST");
        io::stdout().flush()?;
        let (tx, rx) = mpsc::sync_channel(1);
        let valid = self.valid.clone();
        std::thread::spawn(move || {
            let mut input = io::stdin().lock();
            let mut packet = [0; 5];
            if input.read_exact(&mut packet[..1]).is_err() {
                return;
            }
            if packet[0] == b'P' && input.read_exact(&mut packet[1..]).is_err() {
                return;
            }
            if tx.send(packet).is_ok() && packet[0] == b'P' {
                let _ = input.read(&mut [0u8; 1]);
                valid.store(false, Ordering::Release);
            }
        });
        let start = Instant::now();
        let reply = loop {
            if stopped() || start.elapsed() > Duration::from_secs(90) {
                return Err(io::ErrorKind::TimedOut.into());
            }
            match rx.recv_timeout(Duration::from_millis(50)) {
                Ok(b) => break b,
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(_) => return Err(io::ErrorKind::BrokenPipe.into()),
            }
        };
        match reply[0] {
            b'D' => Err(io::ErrorKind::PermissionDenied.into()),
            b'P' if self.approved_mode => Ok(Captured {
                consent: request.clone(),
                valid: self.valid.clone(),
                protected: false,
                pixels: Pixels {
                    width: 1,
                    height: 1,
                    rgba: reply[1..].to_vec(),
                },
            }),
            _ => Err(io::ErrorKind::InvalidData.into()),
        }
    }
    fn print(
        &self,
        _: i64,
        _: Option<(usize, usize)>,
        _: Pixels,
        _: &dyn Fn() -> bool,
    ) -> io::Result<()> {
        Err(io::ErrorKind::PermissionDenied.into())
    }
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let approve = match std::env::args().nth(1).as_deref() {
        Some("allow") => true,
        Some("cancel") => false,
        _ => return Err("use the portal launcher".into()),
    };
    let portal = Arc::new(Window {
        calls: AtomicUsize::new(0),
        valid: Arc::new(AtomicBool::new(true)),
        approved_mode: approve,
    });
    let rt = Runtime::new()?;
    let wait = Duration::from_secs(100);
    let name = "swatch.Client";
    rt.allow_media_output(
        name,
        "outlet",
        MediaOutput {
            portal: portal.clone(),
            own: false,
            desktop: true,
            print: false,
            budget: MediaBudget {
                bytes: 4,
                pixels: 1,
                pages: 1,
            },
        },
        wait,
    )?;
    let id = rt.weave(Path::new("swatch.Client.xs"))?;
    if !rt.run_until(wait, |r| !r.has_pending()) {
        return Err("weave timeout".into());
    }
    let tools = Tools::bind(&rt, id)?;
    let call = || -> Result<_, String> {
        let input = json!({"request":{"target":{"desktop":{"display":"c3dhdGNo"}},"generation":1,"operation":1}});
        match tools.call_within("check", &input.to_string(), None, Some(wait))? {
            Response::Value(v) => Ok(v),
            Response::Draft(d) => {
                let v = d.value().clone();
                d.permit()?.commit()?;
                Ok(v)
            }
        }
    };
    let first = call()?;
    let expected = if approve {
        first == json!({"ok":true})
    } else {
        first["err"]["kind"] == "permission_denied"
    };
    let replay = call()?;
    portal.valid.store(false, Ordering::Release);
    rt.disallow(name, "outlet", wait)?;
    if !expected
        || replay.get("err").is_none()
        || portal.calls.load(Ordering::SeqCst) != 1
        || rt.resource_snapshot() != Default::default()
    {
        return Err("unexpected X result, replay or resource state".into());
    }
    println!(
        "X {} REPLAY_BLOCKED DRAINED",
        if approve { "PIXEL_OK" } else { "DENIED" }
    );
    Ok(())
}
