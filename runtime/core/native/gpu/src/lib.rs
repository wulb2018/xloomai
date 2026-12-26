//! Optional native drivers. No GPU or desktop dependencies in x_runtime.
mod render;
mod surface;
use std::{
    io,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
    time::{Duration, Instant},
};
pub use surface::{FrameStats, NativeGraphics};
use wgpu::util::DeviceExt;
use x_runtime::graphics::{Adapter, Backend, ComputeDriver, Kernel};

fn error(e: impl std::fmt::Display) -> io::Error {
    io::Error::other(e.to_string())
}
fn lost() -> io::Error {
    io::ErrorKind::NotConnected.into()
}
fn unsupported() -> io::Error {
    io::ErrorKind::Unsupported.into()
}
fn instance() -> wgpu::Instance {
    let backends = if cfg!(windows) {
        wgpu::Backends::DX12
    } else {
        wgpu::Backends::VULKAN
    };
    wgpu::Instance::new(&wgpu::InstanceDescriptor {
        backends,
        ..Default::default()
    })
}
struct Context {
    adapter: wgpu::Adapter,
    device: wgpu::Device,
    queue: wgpu::Queue,
    live: Arc<AtomicBool>,
    info: Adapter,
    name: String,
}
impl Context {
    fn create(
        instance: &wgpu::Instance,
        window: Option<&wgpu::Surface<'_>>,
        allow_software: bool,
    ) -> io::Result<Self> {
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::LowPower,
            compatible_surface: window,
            force_fallback_adapter: false,
        }))
        .map_err(error)?;
        let details = adapter.get_info();
        let backend = match details.device_type {
            wgpu::DeviceType::Cpu if allow_software => Backend::Software,
            wgpu::DeviceType::Cpu => return Err(unsupported()),
            _ => match details.backend {
                wgpu::Backend::Dx12 => Backend::D3d12,
                wgpu::Backend::Vulkan => Backend::Vulkan,
                _ => return Err(unsupported()),
            },
        };
        let (device, queue) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
                .map_err(error)?;
        let live = Arc::new(AtomicBool::new(true));
        let flag = live.clone();
        device.on_uncaptured_error(Box::new(move |err| {
            flag.store(false, Ordering::Release);
            eprintln!("GPU error: {err}");
        }));
        let flag = live.clone();
        device.set_device_lost_callback(move |_, _| flag.store(false, Ordering::Release));
        let info = Adapter {
            backend,
            upload_bytes: 64 * 1024 * 1024,
            max_pixels: 8_388_608,
            compute: true,
        };
        Ok(Self {
            adapter,
            device,
            queue,
            live,
            info,
            name: details.name,
        })
    }
    fn poll(&self) -> io::Result<()> {
        self.device.poll(wgpu::PollType::Poll).map_err(error)?;
        self.live
            .load(Ordering::Acquire)
            .then_some(())
            .ok_or_else(lost)
    }
}
pub struct NativeCompute {
    context: Context,
    pipeline: wgpu::ComputePipeline,
}
impl NativeCompute {
    pub fn open(allow_software: bool) -> io::Result<Self> {
        let context = Context::create(&instance(), None, allow_software)?;
        let device = &context.device;
        device.push_error_scope(wgpu::ErrorFilter::Validation);
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("square"),
            source: wgpu::ShaderSource::Wgsl(
                r#"
@group(0) @binding(0) var<storage, read_write> values: array<i32>;
@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>){
 if(id.x<arrayLength(&values)){
   let n=values[id.x]; values[id.x]=n*n;
 }
}"#
                .into(),
            ),
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: None,
            layout: None,
            module: &shader,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        });
        if let Some(e) = pollster::block_on(device.pop_error_scope()) {
            return Err(error(e));
        }
        Ok(Self { context, pipeline })
    }
    pub fn name(&self) -> &str {
        &self.context.name
    }
}
impl ComputeDriver for NativeCompute {
    fn adapter(&self) -> Adapter {
        self.context.info
    }
    fn dispatch(
        &mut self,
        kernel: Kernel,
        input: &[i32],
        wait: Duration,
        stop: &dyn Fn() -> bool,
    ) -> io::Result<Vec<i32>> {
        if kernel != Kernel::Square
            || input.is_empty()
            || input.len() > 65536
            || input.iter().any(|n| !(-46340..=46340).contains(n))
        {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let start = Instant::now();
        let check = || {
            if stop() {
                return Err(io::ErrorKind::Interrupted.into());
            }
            if start.elapsed() >= wait {
                return Err(io::ErrorKind::TimedOut.into());
            }
            self.context.poll()
        };
        check()?;
        let device = &self.context.device;
        let data: Vec<_> = input.iter().flat_map(|v| v.to_le_bytes()).collect();
        let size = data.len() as u64;
        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents: &data,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        });
        let staging = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.pipeline.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: buffer.as_entire_binding(),
            }],
        });
        let mut cmd = device.create_command_encoder(&Default::default());
        {
            let mut pass = cmd.begin_compute_pass(&Default::default());
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(input.len().div_ceil(64) as u32, 1, 1);
        }
        cmd.copy_buffer_to_buffer(&buffer, 0, &staging, 0, size);
        check()?;
        self.context.queue.submit([cmd.finish()]);
        let (tx, rx) = mpsc::channel();
        staging.slice(..).map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        loop {
            check()?;
            match rx.recv_timeout(Duration::from_millis(1)) {
                Ok(r) => {
                    r.map_err(error)?;
                    break;
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => return Err(lost()),
                Err(mpsc::RecvTimeoutError::Timeout) => (),
            }
        }
        let result = staging
            .slice(..)
            .get_mapped_range()
            .as_chunks::<4>()
            .0
            .iter()
            .copied()
            .map(i32::from_le_bytes)
            .collect();
        staging.unmap();
        Ok(result)
    }
}
