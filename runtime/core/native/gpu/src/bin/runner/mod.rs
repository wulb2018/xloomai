use std::{
    path::PathBuf,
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

#[derive(Clone)]
pub struct Invocation {
    pub validate_result: fn(Option<&str>) -> bool,
    pub validate_pixels: fn(usize, usize) -> bool,
    pub image: PathBuf,
    pub strand: String,
    pub key: String,
    pub tool: String,
    pub input: String,
    pub providers: Vec<PathBuf>,
}

fn run(request: &Invocation, driver: NativeGraphics) -> Result<(), String> {
    eprintln!("{} {:?}", driver.name(), driver.adapter());
    let stats = driver.stats();
    let rt = Runtime::new()?;
    let grant = Graphics::new(Arc::new(driver), 1).map_err(|e| e.to_string())?;
    rt.allow_graphics(&request.strand, &request.key, grant, Duration::ZERO)?;
    let response = (|| {
        let id = rt.weave(&request.image)?;
        if rt.strand_name(id).as_ref() != Some(&request.strand) {
            return Err("image does not match granted strand".to_owned());
        }
        for provider in &request.providers {
            rt.weave(provider)?;
        }
        if !rt.run_until(Duration::from_secs(5), |r| !r.has_pending()) {
            return Err("activation timed out".to_owned());
        }
        let tools = Tools::bind(&rt, id)?;
        tools.call_within(
            &request.tool,
            &request.input,
            None,
            Some(Duration::from_secs(120)),
        )
    })();
    let start = std::time::Instant::now();
    let gate = rt.revoke_local(&request.strand, &request.key, Duration::ZERO);
    if !gate.wait(Duration::from_secs(10)) {
        return Err("graphics drain timed out".into());
    }
    eprintln!(
        "submissions={} vertex_bytes={} peak_vertex_bytes={} vertex_reuses={} drain_us={}",
        stats.submissions(),
        stats.vertex_bytes(),
        stats.peak_vertex_bytes(),
        stats.vertex_reuses(),
        start.elapsed().as_micros()
    );
    let Response::Value(v) = response? else {
        return Err("expected direct result".into());
    };
    println!("{v}");
    if v.get("err").is_some() || !(request.validate_result)(v["ok"].as_str()) {
        return Err("tool returned error".into());
    }
    Ok(())
}
struct App {
    request: Invocation,
    allow_software: bool,
    proxy: EventLoopProxy<Result<(), String>>,
    tx: Option<mpsc::SyncSender<Event>>,
    alive: Arc<AtomicBool>,
    minimized: bool,
    result: Option<Result<(), String>>,
    worker: Option<std::thread::JoinHandle<()>>,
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
            .with_title(&self.request.strand)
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
        let request = self.request.clone();
        let alive = self.alive.clone();
        let software = self.allow_software;
        let prepare = NativeGraphics::prepare_window(window, rx, alive, software);
        match std::thread::Builder::new()
            .name("x-present".into())
            .spawn(move || {
                let result = prepare
                    .and_then(|open| open())
                    .map_err(|e| e.to_string())
                    .and_then(|g| run(&request, g));
                let _ = proxy.send_event(result);
            }) {
            Ok(worker) => self.worker = Some(worker),
            Err(e) => {
                self.result = Some(Err(e.to_string()));
                event_loop.exit();
            }
        }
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
pub fn launch(request: Invocation, offscreen: bool, allow_software: bool) -> Result<(), String> {
    if offscreen {
        let (driver, output) =
            NativeGraphics::offscreen(allow_software).map_err(|e| e.to_string())?;
        run(&request, driver)?;
        let data = output
            .recv_timeout(Duration::from_secs(1))
            .map_err(|e| e.to_string())?;
        let changed = data
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|v| *v != &data[..4])
            .count();
        eprintln!("RGBA bytes={} non-background pixels={changed}", data.len());
        if data.is_empty() || !(request.validate_pixels)(data.len(), changed) {
            return Err("empty or unexpected readback".into());
        }
        return Ok(());
    }
    let event_loop = EventLoop::with_user_event()
        .build()
        .map_err(|e| e.to_string())?;
    let mut app = App {
        request,
        allow_software,
        proxy: event_loop.create_proxy(),
        tx: None,
        alive: Arc::new(AtomicBool::new(true)),
        minimized: false,
        result: None,
        worker: None,
    };
    let status = event_loop.run_app(&mut app);
    app.alive.store(false, Ordering::Release);
    if let Some(worker) = app.worker.take() {
        worker.join().map_err(|_| "presentation worker failed")?;
    }
    status.map_err(|e| e.to_string())?;
    app.result.ok_or("window loop ended early")?
}
