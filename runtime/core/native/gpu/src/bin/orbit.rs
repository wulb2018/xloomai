//! Run a trusted orbit.Orbit image with an explicit, single-window grant.
use std::{
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
    time::Duration,
};
use winit::{
    application::ApplicationHandler,
    dpi::PhysicalSize,
    event::{ElementState, WindowEvent},
    event_loop::{ActiveEventLoop, EventLoop, EventLoopProxy},
    keyboard::{Key, NamedKey},
    window::{Window, WindowId},
};
use x_agent::{Response, Tools};
use x_gpu::NativeGraphics;
use x_runtime::{
    graphics::{Event, Graphics, Size, SurfaceFactory},
    Runtime,
};

fn run(path: &Path, steps: u32, driver: NativeGraphics) -> Result<(), String> {
    println!("{} {:?}", driver.name(), driver.adapter());
    let rt = Runtime::new()?;
    let grant = Graphics::new(Arc::new(driver), 1).map_err(|e| e.to_string())?;
    rt.allow_graphics("orbit.Orbit", "gpu", grant, Duration::ZERO)?;
    let id = rt.weave(path)?;
    rt.run_until(Duration::from_secs(2), |r| !r.has_pending());
    let tools = Tools::bind(&rt, id)?;
    let response = tools.call("run", &format!(r#"{{"steps":{steps}}}"#), None);
    let gate = rt.revoke_local("orbit.Orbit", "gpu", Duration::ZERO);
    if !gate.wait(Duration::from_secs(10)) {
        return Err("graphics drain timed out".into());
    }
    let Response::Value(v) = response? else {
        return Err("expected result".into());
    };
    println!("{v}");
    if v["ok"]
        .as_str()
        .is_none_or(|s| !s.starts_with("已呈现") && s != "已关闭")
    {
        return Err(v.to_string());
    }
    Ok(())
}
struct App {
    path: PathBuf,
    steps: u32,
    allow_software: bool,
    proxy: EventLoopProxy<Result<(), String>>,
    tx: Option<mpsc::SyncSender<Event>>,
    alive: Arc<AtomicBool>,
    minimized: bool,
    result: Option<Result<(), String>>,
}
impl App {
    fn send(&self, event: Event) {
        if let Some(tx) = &self.tx {
            if tx.try_send(event).is_err() {
                self.alive.store(false, Ordering::Release);
            }
        }
    }
}
impl ApplicationHandler<Result<(), String>> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.tx.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title("X · 经纬")
            .with_inner_size(PhysicalSize::new(960, 600));
        let window = match event_loop.create_window(attrs) {
            Ok(w) => Arc::new(w),
            Err(e) => {
                self.result = Some(Err(e.to_string()));
                event_loop.exit();
                return;
            }
        };
        let (tx, rx) = mpsc::sync_channel(256);
        self.tx = Some(tx);
        let proxy = self.proxy.clone();
        let path = self.path.clone();
        let alive = self.alive.clone();
        let (software, steps) = (self.allow_software, self.steps);
        let prepare = NativeGraphics::prepare_window(window, rx, alive, software);
        std::thread::spawn(move || {
            let result = prepare
                .and_then(|open| open())
                .map_err(|e| e.to_string())
                .and_then(|g| run(&path, steps, g));
            let _ = proxy.send_event(result);
        });
    }
    fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => self.alive.store(false, Ordering::Release),
            WindowEvent::Resized(PhysicalSize { width, height }) => {
                if width == 0 || height == 0 {
                    self.minimized = true;
                    self.send(Event::Minimized);
                } else {
                    let s = Size {
                        width,
                        height,
                        scale: 1000,
                    };
                    self.send(if self.minimized {
                        Event::Restored(s)
                    } else {
                        Event::Resized(s)
                    });
                    self.minimized = false;
                }
            }
            WindowEvent::KeyboardInput { event, .. } => {
                let key = match event.logical_key {
                    Key::Named(NamedKey::ArrowLeft) => "ArrowLeft",
                    Key::Named(NamedKey::ArrowRight) => "ArrowRight",
                    Key::Named(NamedKey::Escape) => {
                        self.alive.store(false, Ordering::Release);
                        return;
                    }
                    _ => return,
                };
                self.send(Event::Key(key.into(), event.state == ElementState::Pressed));
            }
            _ => (),
        }
    }
    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: Result<(), String>) {
        self.result = Some(event);
        event_loop.exit();
    }
}
fn main() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let path = PathBuf::from(args.next().ok_or("expected path to orbit.Orbit.xs")?);
    let steps = args
        .next()
        .and_then(|s| s.parse().ok())
        .filter(|v| (1..=3600).contains(v))
        .ok_or("expected steps 1..3600")?;
    let mut allow_software = false;
    let mut offscreen = false;
    for arg in args {
        match arg.as_str() {
            "--allow-software" => allow_software = true,
            "--offscreen" => offscreen = true,
            _ => return Err("unknown argument".into()),
        }
    }
    if offscreen {
        let (driver, output) =
            NativeGraphics::offscreen(allow_software).map_err(|e| e.to_string())?;
        run(&path, steps, driver)?;
        let data = output
            .recv_timeout(Duration::from_secs(1))
            .map_err(|e| e.to_string())?;
        let changed = data
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|v| *v != &data[..4])
            .count();
        println!("RGBA bytes={} non-background pixels={changed}", data.len());
        if data.len() != 960 * 600 * 4 || changed == 0 {
            return Err("empty or unexpected readback".into());
        }
        return Ok(());
    }
    let event_loop = EventLoop::with_user_event()
        .build()
        .map_err(|e| e.to_string())?;
    let mut app = App {
        path,
        steps,
        allow_software,
        proxy: event_loop.create_proxy(),
        tx: None,
        alive: Arc::new(AtomicBool::new(true)),
        minimized: false,
        result: None,
    };
    event_loop.run_app(&mut app).map_err(|e| e.to_string())?;
    app.result.ok_or("window loop ended early")?
}
