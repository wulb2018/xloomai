use super::*;
use crate::render::Renderer;
use std::sync::Mutex;
use winit::window::Window;
use x_runtime::graphics::{Event, Frame, Size, Surface, SurfaceFactory};

use std::sync::atomic::AtomicU64;

/// Read after the host has drained the grant. Counts accepted queue submissions.
#[derive(Default, Debug)]
pub struct FrameStats {
    submissions: AtomicU64,
    vertex_bytes: AtomicU64,
    peak_vertex_bytes: AtomicU64,
    vertex_reuses: AtomicU64,
}
impl FrameStats {
    pub(super) fn record(&self, bytes: u64, reused: bool) {
        self.vertex_bytes.fetch_add(bytes, Ordering::Relaxed);
        self.peak_vertex_bytes.fetch_max(bytes, Ordering::Relaxed);
        self.vertex_reuses
            .fetch_add(u64::from(reused), Ordering::Relaxed);
        self.submissions.fetch_add(1, Ordering::Release);
    }
    pub fn submissions(&self) -> u64 {
        self.submissions.load(Ordering::Acquire)
    }
    pub fn vertex_bytes(&self) -> u64 {
        self.vertex_bytes.load(Ordering::Relaxed)
    }
    pub fn peak_vertex_bytes(&self) -> u64 {
        self.peak_vertex_bytes.load(Ordering::Relaxed)
    }
    pub fn vertex_reuses(&self) -> u64 {
        self.vertex_reuses.load(Ordering::Relaxed)
    }
}

/// One host-owned destination per grant. A reopened window gets a new queue.
pub struct NativeGraphics {
    info: Adapter,
    name: String,
    stats: Arc<FrameStats>,
    state: Mutex<Option<Session>>,
}
struct Session {
    renderer: Renderer,
    destination: Destination,
    context: Context,
    last: i64,
}
enum Destination {
    Window {
        surface: wgpu::Surface<'static>,
        window: Arc<Window>,
        config: wgpu::SurfaceConfiguration,
        events: mpsc::Receiver<Event>,
        alive: Arc<AtomicBool>,
    },
    Offscreen {
        target: Option<wgpu::Texture>,
        output: mpsc::SyncSender<Vec<u8>>,
    },
}
impl NativeGraphics {
    /// Acquire the window handle on its owner thread. Initialize the device on the worker.
    pub fn prepare_window(
        window: Arc<Window>,
        events: mpsc::Receiver<Event>,
        alive: Arc<AtomicBool>,
        allow_software: bool,
    ) -> io::Result<impl FnOnce() -> io::Result<Self> + Send> {
        let instance = instance();
        let surface = instance.create_surface(window.clone()).map_err(error)?;
        Ok(move || {
            let c = Context::create(&instance, Some(&surface), allow_software)?;
            let mut config = surface
                .get_default_config(&c.adapter, 1, 1)
                .ok_or_else(unsupported)?;
            config.format = surface
                .get_capabilities(&c.adapter)
                .formats
                .into_iter()
                .find(|f| {
                    matches!(
                        f,
                        wgpu::TextureFormat::Rgba8Unorm | wgpu::TextureFormat::Bgra8Unorm
                    )
                })
                .ok_or_else(unsupported)?;
            config.desired_maximum_frame_latency = 2;
            let format = config.format;
            Self::new(
                c,
                Destination::Window {
                    surface,
                    window,
                    config,
                    events,
                    alive,
                },
                format,
            )
        })
    }
    pub fn offscreen(allow_software: bool) -> io::Result<(Self, mpsc::Receiver<Vec<u8>>)> {
        let c = Context::create(&instance(), None, allow_software)?;
        let (output, rx) = mpsc::sync_channel(1);
        Ok((
            Self::new(
                c,
                Destination::Offscreen {
                    target: None,
                    output,
                },
                wgpu::TextureFormat::Rgba8Unorm,
            )?,
            rx,
        ))
    }
    fn new(c: Context, destination: Destination, format: wgpu::TextureFormat) -> io::Result<Self> {
        let renderer = Renderer::new(&c, format)?;
        Ok(Self {
            info: c.info,
            name: c.name.clone(),
            stats: renderer.stats.clone(),
            state: Mutex::new(Some(Session {
                context: c,
                renderer,
                destination,
                last: 0,
            })),
        })
    }
    pub fn stats(&self) -> Arc<FrameStats> {
        self.stats.clone()
    }
    pub fn name(&self) -> &str {
        &self.name
    }
}
impl SurfaceFactory for NativeGraphics {
    fn adapter(&self) -> Adapter {
        self.info
    }
    fn open(
        &self,
        title: &str,
        size: Size,
        stop: &dyn Fn() -> bool,
    ) -> io::Result<Box<dyn Surface>> {
        if stop() {
            return Err(lost());
        }
        let mut s = self
            .state
            .lock()
            .map_err(|_| lost())?
            .take()
            .ok_or_else(lost)?;
        if let Destination::Window { window, .. } = &s.destination {
            window.set_title(title);
        }
        s.resize(size)?;
        Ok(Box::new(s))
    }
}
impl Session {
    fn resize(&mut self, size: Size) -> io::Result<()> {
        let c = &self.context;
        let (w, h) = size.physical(c.info)?;
        if w.max(h) > c.device.limits().max_texture_dimension_2d as usize {
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        if self.last > 0
            && !self
                .renderer
                .fence(c, self.last, Duration::from_secs(2), &|| false)?
        {
            return Err(io::ErrorKind::TimedOut.into());
        }
        match &mut self.destination {
            Destination::Window {
                surface, config, ..
            } => {
                config.width = w as u32;
                config.height = h as u32;
                surface.configure(&c.device, config);
            }
            Destination::Offscreen { target, .. } => {
                *target = Some(c.device.create_texture(&wgpu::TextureDescriptor {
                    label: None,
                    size: wgpu::Extent3d {
                        width: w as u32,
                        height: h as u32,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                    view_formats: &[],
                }));
            }
        }
        c.poll()
    }
}
impl Surface for Session {
    fn next(&mut self, wait: Duration, stop: &dyn Fn() -> bool) -> io::Result<Option<Event>> {
        let start = Instant::now();
        loop {
            if stop() {
                return Err(io::ErrorKind::Interrupted.into());
            }
            if self.context.poll().is_err() {
                return Ok(Some(Event::DeviceLost));
            }
            let remaining = wait.saturating_sub(start.elapsed());
            let delay = remaining.min(Duration::from_millis(10));
            match &self.destination {
                Destination::Window { events, alive, .. } => {
                    if !alive.load(Ordering::Acquire) {
                        return Ok(Some(Event::Closed));
                    }
                    match events.recv_timeout(delay) {
                        Ok(event) => {
                            if let Event::Resized(size) | Event::Restored(size) = event {
                                self.resize(size)?;
                            }
                            return Ok(Some(event));
                        }
                        Err(mpsc::RecvTimeoutError::Disconnected) => {
                            return Ok(Some(Event::Closed))
                        }
                        Err(mpsc::RecvTimeoutError::Timeout) => (),
                    }
                }
                Destination::Offscreen { .. } => std::thread::sleep(delay),
            }
            if start.elapsed() >= wait {
                return Ok(None);
            }
        }
    }
    fn present(&mut self, f: &Frame, stop: &dyn Fn() -> bool) -> io::Result<()> {
        match &self.destination {
            Destination::Window { surface, alive, .. } => {
                if !alive.load(Ordering::Acquire) {
                    return Err(lost());
                }
                let image = surface.get_current_texture().map_err(error)?;
                self.renderer
                    .submit(&self.context, &image.texture, f, &|| {
                        stop() || !alive.load(Ordering::Acquire)
                    })?;
                image.present();
            }
            Destination::Offscreen { target, .. } => {
                self.renderer
                    .submit(&self.context, target.as_ref().ok_or_else(lost)?, f, stop)?
            }
        }
        self.last = f.number;
        Ok(())
    }
    fn fence(&mut self, n: i64, wait: Duration, stop: &dyn Fn() -> bool) -> io::Result<bool> {
        self.renderer.fence(&self.context, n, wait, stop)
    }
    fn drain(&mut self) {
        if self.last == 0 {
            return;
        }
        let ready = self
            .renderer
            .fence(&self.context, self.last, Duration::from_secs(3), &|| false);
        if !matches!(ready, Ok(true)) {
            self.context.device.destroy();
            return;
        }
        if let Destination::Offscreen {
            target: Some(target),
            output,
        } = &self.destination
        {
            if let Ok(data) = readback(&self.context, target) {
                let _ = output.try_send(data);
            }
        }
    }
}
fn readback(c: &Context, target: &wgpu::Texture) -> io::Result<Vec<u8>> {
    let row = target.width() * 4;
    let stride = row.next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let size = stride as u64 * target.height() as u64;
    let buf = c.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = c.device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        target.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buf,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(stride),
                rows_per_image: None,
            },
        },
        target.size(),
    );
    c.queue.submit([encoder.finish()]);
    let (tx, rx) = mpsc::channel();
    buf.slice(..).map_async(wgpu::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    let start = Instant::now();
    loop {
        c.poll()?;
        match rx.recv_timeout(Duration::from_millis(2)) {
            Ok(r) => {
                r.map_err(error)?;
                break;
            }
            Err(mpsc::RecvTimeoutError::Timeout) if start.elapsed() < Duration::from_secs(3) => (),
            _ => return Err(lost()),
        }
    }
    let data = buf
        .slice(..)
        .get_mapped_range()
        .chunks_exact(stride as usize)
        .flat_map(|r| r[..row as usize].iter().copied())
        .collect();
    buf.unmap();
    Ok(data)
}
