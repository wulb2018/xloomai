mod support;
use serde_json::{json, Value};
use std::{
    io,
    path::Path,
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};
use support::{invoke, WAIT};
use x_agent::Tools;
use x_runtime::{graphics::*, Runtime};

#[derive(Default)]
struct Stats {
    times: Vec<u128>,
    peak: usize,
    drained: usize,
    checked: usize,
    draining: bool,
}
#[derive(Clone)]
struct Factory {
    mode: &'static str,
    stats: Arc<Mutex<Stats>>,
}
struct Screen {
    factory: Factory,
    step: usize,
    start: Instant,
}
impl SurfaceFactory for Factory {
    fn adapter(&self) -> Adapter {
        Adapter {
            backend: Backend::Software,
            upload_bytes: 1 << 20,
            max_pixels: 2_000_000,
            compute: false,
        }
    }
    fn open(&self, _: &str, size: Size, _: &dyn Fn() -> bool) -> io::Result<Box<dyn Surface>> {
        assert_eq!(size.physical(self.adapter())?, (960, 600));
        Ok(Box::new(Screen {
            factory: self.clone(),
            step: 0,
            start: Instant::now(),
        }))
    }
}
impl Surface for Screen {
    fn next(&mut self, _: Duration, _: &dyn Fn() -> bool) -> io::Result<Option<Event>> {
        self.start = Instant::now();
        self.step += 1;
        let resized = Size {
            width: 801,
            height: 501,
            scale: 1500,
        };
        Ok(match (self.factory.mode, self.step) {
            ("frames", 1) => Some(Event::Minimized),
            ("frames", 2) => None,
            ("frames", 3) => Some(Event::Restored(resized)),
            ("frames", 4) => Some(Event::Resized(Size {
                scale: 1250,
                ..resized
            })),
            ("lost", 2) => Some(Event::DeviceLost),
            _ => None,
        })
    }
    fn allows(&self, asset: i64) -> bool {
        assert_eq!(asset, 17);
        self.factory.stats.lock().unwrap().checked += 1;
        false
    }
    fn present(&mut self, frame: &Frame, _: &dyn Fn() -> bool) -> io::Result<()> {
        let mut s = self.factory.stats.lock().unwrap();
        assert_eq!(frame.number as usize, s.times.len() + 1);
        if self.factory.mode == "frames" {
            assert_eq!(self.step, frame.number as usize + 2);
            let px = if self.step == 3 {
                (1202, 752)
            } else {
                (1002, 627)
            };
            assert_eq!(frame.size.physical(self.factory.adapter())?, px);
        }
        assert_eq!(frame.vertices.len() % 24, 0);
        assert!(!frame.draws.is_empty());
        s.peak = s
            .peak
            .max(frame.vertices.len() + frame.texture.as_ref().unwrap().rgba.len());
        Ok(())
    }
    fn fence(&mut self, _: i64, _: Duration, _: &dyn Fn() -> bool) -> io::Result<bool> {
        self.factory
            .stats
            .lock()
            .unwrap()
            .times
            .push(self.start.elapsed().as_micros());
        Ok(self.factory.mode != "pending")
    }
    fn drain(&mut self) {
        if self.factory.mode == "pending" {
            self.factory.stats.lock().unwrap().draining = true;
            thread::sleep(Duration::from_millis(200));
        }
        self.factory.stats.lock().unwrap().drained += 1;
    }
}
fn run(mode: &'static str) -> Value {
    let stats = Arc::new(Mutex::new(Stats::default()));
    let rt = Runtime::new().unwrap();
    let name = "orbit.Orbit";
    let factory = Arc::new(Factory {
        mode,
        stats: stats.clone(),
    });
    rt.allow_graphics(name, "gpu", Graphics::new(factory, 1).unwrap(), WAIT)
        .unwrap();
    let image = if mode == "bad" {
        "bad/orbit.Orbit.xs"
    } else {
        "orbit.Orbit.xs"
    };
    let id = rt.weave(Path::new(image)).unwrap();
    assert!(rt.run_until(WAIT, |r| !r.has_pending()));
    let t = Tools::bind(&rt, id).unwrap();
    let result = invoke(&t, "run", json!({"steps":102}));
    match mode {
        "bad" => assert_eq!(result["err"]["kind"], "permission_denied", "{result}"),
        "frames" => assert_eq!(result["ok"], "已呈现 100 帧", "{result}"),
        "lost" => assert_eq!(result["ok"], "设备丢失", "{result}"),
        "pending" => {
            assert_eq!(result["ok"], "等待帧完成超时", "{result}");
            let start = Instant::now();
            while !stats.lock().unwrap().draining {
                assert!(start.elapsed() < WAIT);
                thread::sleep(Duration::from_millis(1));
            }
            assert_eq!(stats.lock().unwrap().drained, 0);
            let ids = rt.update(&["next/orbit.Orbit.xs".into()]).unwrap();
            assert_ne!(ids[0], id);
        }
        _ => unreachable!(),
    }
    rt.disallow(name, "gpu", WAIT).unwrap();
    let mut s = stats.lock().unwrap();
    assert_eq!(s.drained, 1);
    assert_eq!(s.checked, usize::from(mode == "bad"));
    s.times.sort();
    if mode == "frames" {
        assert_eq!(s.times.len(), 100);
        json!({"upload":s.peak,"us":[s.times[49],s.times[94],s.times[98],s.times[99]]})
    } else {
        assert_eq!(s.times.len(), usize::from(mode != "bad"));
        result
    }
}
fn main() {
    for (c, expected) in [
        (Compute::new(None).unwrap(), false),
        (Compute::software(), true),
    ] {
        let rt = Runtime::new().unwrap();
        rt.allow_compute("orbit.Squares", "compute", c, WAIT)
            .unwrap();
        let id = rt.weave(Path::new("orbit.Squares.xs")).unwrap();
        assert!(rt.run_until(WAIT, |r| !r.has_pending()));
        let t = Tools::bind(&rt, id).unwrap();
        assert_eq!(invoke(&t, "verify", json!({})), json!({"ok":expected}));
        rt.disallow("orbit.Squares", "compute", WAIT).unwrap();
    }
    println!(
        "{}",
        json!({"frames":run("frames"),"bad":run("bad"),"lost":run("lost"),"pending":run("pending")})
    );
}
