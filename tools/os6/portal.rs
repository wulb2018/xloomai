mod support;
use serde_json::json;
use std::{
    io,
    path::Path,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc,
    },
};
use support::{invoke, WAIT};
use x_agent::Tools;
use x_runtime::{
    CaptureTarget, Captured, Consent, MediaBudget, MediaOutput, MediaPortal, Pixels, Runtime,
};
struct Fixture(AtomicUsize);
impl MediaPortal for Fixture {
    fn capture(
        &self,
        request: &Consent,
        budget: MediaBudget,
        _: &dyn Fn() -> bool,
    ) -> io::Result<Captured> {
        assert_eq!(budget.bytes, 4);
        assert_eq!(request.target, CaptureTarget::Desktop(b"one".to_vec()));
        let n = request.operation;
        assert_eq!(n as usize, self.0.fetch_add(1, Ordering::SeqCst) + 1);
        let mut consent = request.clone();
        match n {
            1 => return Err(io::ErrorKind::PermissionDenied.into()),
            2 => consent.target = CaptureTarget::Desktop(b"two".to_vec()),
            3 => consent.generation += 1,
            4..=7 => {}
            _ => unreachable!(),
        }
        Ok(Captured {
            consent,
            protected: n == 4,
            valid: Arc::new(AtomicBool::new(n != 5)),
            pixels: Pixels {
                width: if n == 6 { usize::MAX } else { 1 },
                height: 1,
                rgba: b"rgba".to_vec(),
            },
        })
    }
    fn print(
        &self,
        _: i64,
        _: Option<(usize, usize)>,
        _: Pixels,
        _: &dyn Fn() -> bool,
    ) -> io::Result<()> {
        unreachable!()
    }
}
fn main() {
    let portal = Arc::new(Fixture(AtomicUsize::new(0)));
    let rt = Runtime::new().unwrap();
    let name = "portal.Client";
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
        WAIT,
    )
    .unwrap();
    let id = rt.weave(Path::new("portal.Client.xs")).unwrap();
    assert!(rt.run_until(WAIT, |r| !r.has_pending()));
    let t = Tools::bind(&rt, id).unwrap();
    let call = |operation: i64| {
        invoke(
            &t,
            "pixel",
            json!({"request":{"target":{"desktop":{"display":"b25l"}},"generation":1,"operation":operation}}),
        )
    };
    for n in 1..=7 {
        let response = call(n);
        if n == 7 {
            assert_eq!(response, json!({"ok":true}));
        } else if n < 6 {
            assert_eq!(response["err"]["kind"], "permission_denied", "{response}");
        } else {
            assert!(response.get("err").is_some(), "{response}");
        }
        assert!(call(n).get("err").is_some());
    }
    assert_eq!(portal.0.load(Ordering::SeqCst), 7);
    rt.disallow(name, "outlet", WAIT).unwrap();
    assert_eq!(rt.resource_snapshot(), Default::default());
    println!(
        "{}",
        json!({"accepted":1,"denied":5,"oversize":1,"replay_blocked":7})
    );
}
