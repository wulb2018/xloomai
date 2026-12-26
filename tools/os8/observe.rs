mod support;
use serde_json::{json, Value};
use std::{
    io,
    path::Path,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};
use support::{invoke, WAIT};
use x_agent::Tools;
use x_runtime::admin::Value as Field;
use x_runtime::{admin::*, devices::*, Runtime};

struct Service(Mutex<(i64, Field)>);
impl Backend for Service {
    fn source(&self) -> Source {
        Source::Service
    }
    fn state(&self) -> io::Result<(i64, Field)> {
        Ok(self.0.lock().unwrap().clone())
    }
    fn commit(&self, c: &Change) -> io::Result<()> {
        let mut s = self.0.lock().unwrap();
        assert_eq!(s.0, c.before.revision);
        assert_eq!(s.1, c.before.value);
        *s = (s.0 + 1, c.desired.clone());
        Ok(())
    }
}
fn admin_probe() -> Value {
    let rt = Runtime::new().unwrap();
    let name = "observe.Service";
    let service = Arc::new(Service(Mutex::new((1, Field::Permission(10)))));
    let view = View::new(10, 1, service.clone()).unwrap();
    let other = View::new(10, 2, service.clone()).unwrap();
    assert_ne!(view.target(), other.target());
    let reports = Diagnostics::new(view.clone(), 512).unwrap();
    let dir = std::env::current_dir().unwrap().join("ledger");
    std::fs::create_dir(&dir).unwrap();
    let expected = Change {
        operation: 7,
        before: view.read().unwrap(),
        desired: Field::Permission(11),
        undo_of: None,
    };
    let write = Arc::new(Maintenance {
        view: view.clone(),
        ledger: Ledger::open(dir).unwrap(),
        approved: Arc::new(move |c| *c == expected),
    });
    rt.allow_inspector(name, "reader", view.clone(), WAIT)
        .unwrap();
    rt.allow_maintenance(name, "writer", write, WAIT).unwrap();
    rt.allow_diagnostics(name, "reports", reports.clone(), WAIT)
        .unwrap();
    let id = rt.weave(Path::new("observe.Service.xs")).unwrap();
    assert!(rt.run_until(WAIT, |r| !r.has_pending()));
    let t = Tools::bind(&rt, id).unwrap();
    let before = invoke(&t, "current", json!({}))["ok"].clone();
    assert_eq!(before["revision"], 1, "{before}");
    let change = |operation: i64, profile: i64| {
        invoke(
            &t,
            "transition",
            json!({"change":{"operation":operation,"before":before,"desired":{"permission":{"profile":profile}},"undo_of":null}}),
        )
    };
    assert!(change(6, 11).get("err").is_some());
    assert_eq!(view.read().unwrap().revision, 1);
    for _ in 0..2 {
        assert_eq!(change(7, 11), json!({"ok":true}));
    }
    assert!(change(7, 12).get("err").is_some());
    assert_eq!(service.state().unwrap(), (2, Field::Permission(11)));
    view.publish(101, None, Activity::Access, Some(22)).unwrap();
    view.publish(102, None, Activity::Crash, Some(33)).unwrap();
    other.publish(101, None, Activity::Shutdown, None).unwrap();
    let report = |generation: i64, trace: i64, limit: i64| {
        let mut target = before["target"].clone();
        target["generation"] = json!(generation);
        invoke(
            &t,
            "report",
            json!({"target":target,"trace":trace,"limit":limit}),
        )
    };
    let g = view.target().generation;
    for result in [
        report(other.target().generation, 101, 512),
        report(g, 103, 512),
        report(g, 101, 1),
        report(g, 101, 513),
    ] {
        assert!(result.get("err").is_some(), "{result}");
    }
    let result = report(g, 101, 512);
    let token = result["ok"].as_i64().unwrap_or_else(|| panic!("{result}"));
    let bytes = reports.take(token).unwrap();
    assert!(reports.take(token).is_none());
    let events: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(
        events,
        json!([{"sequence":1,"trace":101,"activity":"Access","location":null,"code":22}])
    );
    for key in ["writer", "reader", "reports"] {
        rt.disallow(name, key, WAIT).unwrap();
    }
    assert_eq!(rt.resource_snapshot(), Default::default());
    json!({"commits":1,"report_bytes":bytes.len(),"events":events.as_array().unwrap().len()})
}

struct Driver(AtomicUsize, Arc<AtomicUsize>);
struct Handle(Arc<AtomicUsize>);
impl Drop for Handle {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}
impl PortDriver for Driver {
    fn open(&self, w: bool, x: bool, _: &dyn Fn() -> bool) -> io::Result<Box<dyn Port>> {
        assert!(!w && x);
        match self.0.fetch_add(1, Ordering::SeqCst) {
            0 => Err(io::ErrorKind::NotFound.into()),
            1 => Err(io::ErrorKind::PermissionDenied.into()),
            _ => Ok(Box::new(Handle(self.1.clone()))),
        }
    }
}
impl Port for Handle {
    fn read(
        &mut self,
        _: &mut [u8],
        _: Duration,
        _: &dyn Fn() -> bool,
    ) -> io::Result<Option<usize>> {
        unreachable!()
    }
    fn write(&mut self, _: &[u8], _: Duration, _: &dyn Fn() -> bool) -> io::Result<usize> {
        unreachable!()
    }
}
fn devices_probe() -> Value {
    let rt = Runtime::new().unwrap();
    let name = "observe.Serial";
    let bus = Discovery::new();
    let attach = || bus.attach(Kind::Serial, b"virtual".to_vec()).unwrap();
    let old = attach();
    let driver = Arc::new(Driver(AtomicUsize::new(0), Arc::new(AtomicUsize::new(0))));
    let grant = |device| {
        rt.allow_ports(
            name,
            "ports",
            Ports::new(bus.clone(), device, 9600, false, 64, driver.clone()).unwrap(),
            WAIT,
        )
        .unwrap()
    };
    rt.allow_discovery(name, "bus", bus.clone(), WAIT).unwrap();
    grant(old.clone());
    let id = rt.weave(Path::new("observe.Serial.xs")).unwrap();
    let drain = || assert!(rt.run_until(WAIT, |r| !r.has_pending()));
    drain();
    let t = Tools::bind(&rt, id).unwrap();
    let scan = || invoke(&t, "scan", json!({}))["ok"].clone();
    let open = |device: &Value, w: bool| {
        invoke(
            &t,
            "twice",
            json!({"request":{"device":device,"channel":{"serial":{"baud":9600}},"exclusive":true,"writable":w,"capacity":64}}),
        )
    };
    let first = scan()["devices"][0].clone();
    assert_eq!(first["generation"], old.generation);
    assert!(open(&first, true).get("err").is_some());
    assert_eq!(driver.0.load(Ordering::SeqCst), 0);
    let missing = open(&first, false);
    let denied = open(&first, false);
    assert_eq!(denied["err"]["kind"], "permission_denied", "{denied}");
    assert_eq!(missing["err"]["kind"], "not_found");
    for _ in 0..2 {
        assert_eq!(open(&first, false), json!({"ok":true}));
    }
    bus.remove(&old).unwrap();
    let replugged = attach();
    assert!(bus.remove(&old).is_err());
    assert!(bus.contains(&replugged));
    assert!(open(&first, false).get("err").is_some());
    bus.set_awake(false).unwrap();
    assert_eq!(scan()["awake"], false);
    bus.set_awake(true).unwrap();
    let awake = scan();
    assert_eq!(awake["awake"], true);
    assert_eq!(awake["devices"], json!([]));
    let fresh = attach();
    let current = scan()["devices"][0].clone();
    assert_ne!(fresh.generation, old.generation);
    assert!(open(&current, false).get("err").is_some());
    rt.disallow(name, "ports", WAIT).unwrap();
    grant(fresh);
    drain();
    assert_eq!(open(&current, false), json!({"ok":true}));
    for key in ["ports", "bus"] {
        rt.disallow(name, key, WAIT).unwrap();
    }
    assert_eq!(driver.0.load(Ordering::SeqCst), 5);
    assert_eq!(driver.1.load(Ordering::SeqCst), 3);
    assert_eq!(rt.resource_snapshot(), Default::default());
    json!({"missing":missing["err"]["kind"],"denied":denied["err"]["kind"],"released":3})
}
fn main() {
    let self_sample = SelfProcess.metrics().unwrap();
    assert_eq!(self_sample.processes, Some(1));
    assert!(self_sample.memory.unwrap() > 0);
    #[cfg(target_os = "linux")]
    let limits = {
        let group = OwnCgroup::open(Ceilings {
            memory: Limit::Finite(33554432),
            cpu: Limit::Finite(250),
            tasks: Limit::Finite(16),
        })
        .unwrap();
        let m = group.metrics().unwrap();
        // Check the kernel files independently. A missing controller must not
        // turn into a finite promise just because the host supplied a cap.
        let rows = std::fs::read_to_string("/proc/self/cgroup").unwrap();
        let rel = rows.lines().find_map(|s| s.strip_prefix("0::/")).unwrap();
        let root = Path::new("/sys/fs/cgroup");
        let path = root.join(rel);
        for (file, cap, actual) in [
            ("memory.max", 33554432, m.memory_limit),
            ("cpu.max", 250, m.cpu),
            ("pids.max", 16, m.process_limit),
        ] {
            let mut expected = Some(cap);
            for dir in path.ancestors().take_while(|d| *d != root) {
                let data = match std::fs::read_to_string(dir.join(file)) {
                    Ok(data) => data,
                    Err(e) if e.kind() == io::ErrorKind::NotFound => {
                        expected = None;
                        break;
                    }
                    Err(e) => panic!("{file}: {e}"),
                };
                let mut parts = data.split_whitespace();
                let quota = parts.next().unwrap();
                if quota != "max" {
                    let mut n = quota.parse::<u64>().unwrap();
                    if file == "cpu.max" {
                        n = n * 1000 / parts.next().unwrap().parse::<u64>().unwrap();
                    }
                    expected = expected.map(|v| v.min(n));
                }
            }
            match (expected, actual) {
                (Some(n), Limit::Finite(value)) => assert_eq!(n, value, "{file}"),
                (None, Limit::Unknown) => {}
                _ => panic!("{file}: {expected:?} vs {actual:?}"),
            }
        }
        format!("{:?}/{:?}/{:?}", m.memory_limit, m.cpu, m.process_limit)
    };
    #[cfg(windows)]
    let limits = "not_sampled";
    println!(
        "{}",
        json!({"admin":admin_probe(),"ports":devices_probe(),"limits":limits})
    );
}
