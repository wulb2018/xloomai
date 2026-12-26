mod support;
use serde_json::{json, Value};
use std::{
    io,
    path::Path,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc, Weak,
    },
};
use support::{invoke, WAIT};
use x_agent::Tools;
use x_runtime::{pcm, Audio, Runtime, Speech};

struct Adapter {
    next: AtomicUsize,
    catalog: Weak<pcm::Catalog>,
    closed: Arc<AtomicUsize>,
}
struct Stream(usize, Weak<pcm::Catalog>, Arc<AtomicUsize>);
impl pcm::Device for Adapter {
    fn open(&self, recording: bool, rate: u32) -> io::Result<Box<dyn pcm::Stream>> {
        let n = self.next.fetch_add(1, Ordering::SeqCst);
        assert_eq!(rate, 16000);
        assert_eq!(recording, n != 7);
        Ok(Box::new(Stream(
            n,
            self.catalog.clone(),
            self.closed.clone(),
        )))
    }
}
impl Drop for Stream {
    fn drop(&mut self) {
        self.2.fetch_add(1, Ordering::SeqCst);
    }
}
impl pcm::Stream for Stream {
    fn capture(&mut self) -> io::Result<Option<Vec<i16>>> {
        match self.0 {
            0 => Ok(None),
            1 => Ok(Some(vec![])),
            2 => Ok(Some(vec![511])),
            3 => Ok(Some(vec![-512])),
            4 => Ok(Some(vec![32767])),
            5 => Err(io::ErrorKind::NotConnected.into()),
            6 => {
                self.1.upgrade().unwrap().replace(vec![])?;
                Ok(Some(vec![1024]))
            }
            _ => unreachable!(),
        }
    }
    fn play(&mut self, data: &[i16]) -> io::Result<usize> {
        assert_eq!(data, &[0x6261, 0x6463]);
        Ok(1)
    }
}
fn main() {
    let catalog = Arc::new(pcm::Catalog::default());
    let adapter = Arc::new(Adapter {
        next: AtomicUsize::new(0),
        catalog: Arc::downgrade(&catalog),
        closed: Arc::new(AtomicUsize::new(0)),
    });
    let publish = || {
        catalog
            .replace(vec![pcm::Port {
                id: b"virtual".to_vec(),
                label: "fixture".into(),
                default: true,
                input: true,
                output: true,
                device: adapter.clone(),
            }])
            .unwrap()
    };
    publish();
    let rt = Runtime::new().unwrap();
    let name = "audio.Virtual";
    rt.allow_speech(
        name,
        "speech",
        Speech {
            devices: Some(catalog.clone()),
            ..Default::default()
        },
        WAIT,
    )
    .unwrap();
    let grant = |record| {
        rt.allow_audio(
            name,
            "audio",
            Audio {
                catalog: catalog.clone(),
                record,
                play: !record,
            },
            WAIT,
        )
        .unwrap()
    };
    grant(true);
    let id = rt.weave(Path::new("audio.Virtual.xs")).unwrap();
    let ready = || assert!(rt.run_until(WAIT, |r| !r.has_pending()));
    ready();
    let tools = Tools::bind(&rt, id).unwrap();
    let list = || invoke(&tools, "devices", json!({}))["ok"].clone();
    let sample = |device: &Value, volume: i64| {
        invoke(&tools, "sample", json!({"device":device,"volume":volume}))
    };
    let output = |device: &Value| invoke(&tools, "output", json!({"device":device}));
    let old = list()[0].clone();
    assert_eq!(output(&old)["err"]["kind"], "permission_denied");
    assert_eq!(sample(&old, 100), json!({"ok":"idle"}));
    let empty = sample(&old, 100);
    assert!(empty.get("err").is_some(), "{empty}");
    for (volume, pcm, voice) in [
        (100, "/wE=", false),
        (100, "AP4=", true),
        (0, "AAA=", false),
    ] {
        assert_eq!(
            sample(&old, volume),
            json!({"ok":{"samples":{"pcm":pcm,"voice":voice}}})
        );
    }
    for _ in 0..2 {
        assert_eq!(sample(&old, 100), json!({"ok":"disconnected"}));
    }
    assert_eq!(list(), json!([]));
    publish();
    let new = list()[0].clone();
    assert_ne!(new["epoch"], old["epoch"]);
    assert!(sample(&old, 100).get("err").is_some());
    rt.disallow(name, "audio", WAIT).unwrap();
    grant(false);
    ready();
    assert_eq!(sample(&new, 100)["err"]["kind"], "permission_denied");
    assert_eq!(output(&new), json!({"ok":1}));
    for key in ["audio", "speech"] {
        rt.disallow(name, key, WAIT).unwrap();
    }
    assert_eq!(rt.resource_snapshot(), Default::default());
    assert_eq!(adapter.next.load(Ordering::SeqCst), 8);
    assert_eq!(adapter.closed.load(Ordering::SeqCst), 8);
    println!(
        "{}",
        json!({"streams":8,"empty":empty["err"]["kind"],"threshold":512,"short_write":1})
    );
}
