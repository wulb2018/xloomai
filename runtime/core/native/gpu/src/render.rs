use super::*;
use std::sync::atomic::AtomicI64;
use x_runtime::graphics::{Frame, Shader};

pub(super) struct Renderer {
    pipelines: Vec<wgpu::RenderPipeline>,
    sampler: wgpu::Sampler,
    layout: wgpu::BindGroupLayout,
    complete: Arc<AtomicI64>,
    slots: [Option<(i64, wgpu::Buffer)>; 2],
    pub stats: Arc<FrameStats>,
    depth: Option<((u32, u32), wgpu::TextureView)>,
}
fn key(draw: &x_runtime::graphics::Draw) -> usize {
    usize::from(draw.depth) * 4
        + usize::from(draw.blend) * 2
        + usize::from(draw.shader == Shader::Textured)
}
fn extent(w: u32, h: u32) -> wgpu::Extent3d {
    wgpu::Extent3d {
        width: w,
        height: h,
        depth_or_array_layers: 1,
    }
}
fn make_texture(
    device: &wgpu::Device,
    size: wgpu::Extent3d,
    format: wgpu::TextureFormat,
    usage: wgpu::TextureUsages,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
    })
}
impl Renderer {
    pub fn new(c: &Context, format: wgpu::TextureFormat) -> io::Result<Self> {
        let d = &c.device;
        d.push_error_scope(wgpu::ErrorFilter::Validation);
        let shader = d.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("X Frame"),
            source: wgpu::ShaderSource::Wgsl(include_str!("frame.wgsl").into()),
        });
        let layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let pipeline_layout = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[&layout],
            push_constant_ranges: &[],
        });
        let sampler = d.create_sampler(&wgpu::SamplerDescriptor::default());
        let mut pipelines = Vec::new();
        for k in 0..8 {
            let textured = k & 1 != 0;
            let depth = k & 4 != 0;
            let descriptor = wgpu::RenderPipelineDescriptor {
                label: None,
                layout: textured.then_some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vertex"),
                    compilation_options: Default::default(),
                    buffers: &[wgpu::VertexBufferLayout {
                        array_stride: 24,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: &wgpu::vertex_attr_array![0=>Float32x3,1=>Float32x2,2=>Unorm8x4],
                    }],
                },
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: depth,
                    depth_compare: if depth {
                        wgpu::CompareFunction::Less
                    } else {
                        wgpu::CompareFunction::Always
                    },
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(if textured { "textured" } else { "color" }),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: (k & 2 != 0).then_some(wgpu::BlendState::ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview: None,
                cache: None,
            };
            pipelines.push(d.create_render_pipeline(&descriptor));
        }
        if let Some(e) = pollster::block_on(d.pop_error_scope()) {
            return Err(error(e));
        }
        Ok(Self {
            pipelines,
            sampler,
            layout,
            complete: Arc::new(AtomicI64::new(0)),
            slots: [None, None],
            stats: Arc::default(),
            depth: None,
        })
    }
    fn upload(&self, c: &Context, t: &x_runtime::graphics::Texture) -> io::Result<wgpu::BindGroup> {
        let size = extent(t.width as u32, t.height as u32);
        let texture = make_texture(
            &c.device,
            size,
            wgpu::TextureFormat::Rgba8Unorm,
            wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        );
        let row = t.width * 4;
        let packed;
        let bytes = if row == t.stride {
            &t.rgba
        } else {
            packed = t
                .rgba
                .chunks_exact(t.stride)
                .flat_map(|r| r[..row].iter().copied())
                .collect::<Vec<_>>();
            &packed
        };
        c.queue.write_texture(
            texture.as_image_copy(),
            bytes,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row as u32),
                rows_per_image: None,
            },
            size,
        );
        let view = texture.create_view(&Default::default());
        Ok(c.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        }))
    }
    pub fn submit(
        &mut self,
        c: &Context,
        target: &wgpu::Texture,
        frame: &Frame,
        stop: &dyn Fn() -> bool,
    ) -> io::Result<()> {
        c.poll()?;
        let d = &c.device;
        let dims = (target.width(), target.height());
        // Reserve three color images and one depth image, plus two equal slots
        // for in-flight uploads. Include a staging copy with padded texture rows.
        let targets = u64::from(dims.0) * u64::from(dims.1) * 16;
        let mut slot = 2 * frame.vertices.len() as u64;
        if let Some(t) = &frame.texture {
            let max = d.limits().max_texture_dimension_2d as usize;
            if t.width > max || t.height > max {
                return Err(io::ErrorKind::FileTooLarge.into());
            }
            let row = t.width as u64 * 4;
            let pitch = row.next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT.into());
            slot += (row + pitch) * t.height as u64;
        }
        if targets + 2 * slot > 384 * 1024 * 1024 {
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        if self.depth.as_ref().is_none_or(|(size, _)| *size != dims) {
            // Resize has already waited for the old queue. Free both slots
            // before budgeting a different render target.
            self.slots = [None, None];
            let depth = make_texture(
                d,
                extent(dims.0, dims.1),
                wgpu::TextureFormat::Depth32Float,
                wgpu::TextureUsages::RENDER_ATTACHMENT,
            );
            self.depth = Some((dims, depth.create_view(&Default::default())));
        }
        let index = frame.number as usize % self.slots.len();
        if self.slots[index]
            .as_ref()
            .is_some_and(|(n, _)| *n > self.complete.load(Ordering::Acquire))
        {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        let view = target.create_view(&Default::default());
        let binding = frame
            .texture
            .as_ref()
            .map(|t| self.upload(c, t))
            .transpose()?;
        let entry = &mut self.slots[index];
        let bytes = frame.vertices.len() as u64;
        if entry.as_ref().is_some_and(|(_, b)| b.size() != bytes) {
            *entry = None;
        }
        let mut reused = false;
        if bytes != 0 {
            reused = entry.is_some();
            let (n, buffer) = entry.get_or_insert_with(|| {
                (
                    0,
                    d.create_buffer(&wgpu::BufferDescriptor {
                        label: None,
                        size: bytes,
                        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                        mapped_at_creation: false,
                    }),
                )
            });
            c.queue.write_buffer(buffer, 0, &frame.vertices);
            *n = frame.number;
        }
        let mut encoder = d.create_command_encoder(&Default::default());
        {
            let [r, g, b, a] = frame.clear.map(|v| v as f64 / 255.0);
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color { r, g, b, a }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth.as_ref().unwrap().1,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            if let Some((_, v)) = entry.as_ref() {
                pass.set_vertex_buffer(0, v.slice(..));
            }
            for draw in &frame.draws {
                pass.set_pipeline(&self.pipelines[key(draw)]);
                if draw.shader == Shader::Textured {
                    pass.set_bind_group(0, binding.as_ref().ok_or_else(unsupported)?, &[]);
                }
                pass.draw(draw.first as u32..(draw.first + draw.count) as u32, 0..1);
            }
        }
        if stop() {
            return Err(io::ErrorKind::Interrupted.into());
        }
        c.poll()?;
        c.queue.submit([encoder.finish()]);
        self.stats.record(bytes, reused);
        let done = self.complete.clone();
        let number = frame.number;
        c.queue.on_submitted_work_done(move || {
            done.fetch_max(number, Ordering::Release);
        });
        c.poll()
    }
    pub fn fence(
        &self,
        c: &Context,
        n: i64,
        wait: Duration,
        stop: &dyn Fn() -> bool,
    ) -> io::Result<bool> {
        let start = Instant::now();
        loop {
            c.poll()?;
            if stop() {
                return Err(io::ErrorKind::Interrupted.into());
            }
            if self.complete.load(Ordering::Acquire) >= n {
                return Ok(true);
            }
            if start.elapsed() >= wait {
                return Ok(false);
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}
