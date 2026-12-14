//! Drawing the image window with a GPU, through Vulkan. Entirely
//! optional: without a real GPU, or after any failure, the CPU draws instead.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use winit::event_loop::OwnedDisplayHandle;
use winit::window::Window as WinitWindow;
use xv_core::Image;
use xv_ui::canvas::Layer;

pub struct Gpu {
    instance: wgpu::Instance,
    adapter: wgpu::Adapter,
    renderer: Renderer,
}

/// A window the GPU draws into.
pub struct Screen {
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
}

impl Gpu {
    /// Set up for `window`. `None` if there is no GPU worth using.
    pub fn new(display: OwnedDisplayHandle, window: &Arc<WinitWindow>) -> Option<(Gpu, Screen)> {
        let descriptor = wgpu::InstanceDescriptor::new_with_display_handle(Box::new(display));
        let instance = instance(descriptor);
        let surface = instance.create_surface(window.clone()).ok()?;
        let (adapter, renderer) = choose(&instance, Some(&surface))?;
        let gpu = Gpu {
            instance,
            adapter,
            renderer,
        };
        let screen = gpu.configure(surface, window)?;
        Some((gpu, screen))
    }

    /// Another window, after the first was closed.
    pub fn screen(&self, window: &Arc<WinitWindow>) -> Option<Screen> {
        let surface = self.instance.create_surface(window.clone()).ok()?;
        self.configure(surface, window)
    }

    fn configure(
        &self,
        surface: wgpu::Surface<'static>,
        window: &Arc<WinitWindow>,
    ) -> Option<Screen> {
        let size = window.inner_size();
        let caps = surface.get_capabilities(&self.adapter);
        let mut config =
            surface.get_default_config(&self.adapter, size.width.max(1), size.height.max(1))?;
        config.format = self.renderer.format;
        // Never wait for the desktop to ask for a frame: it may not, and the
        // whole viewer would stop.
        config.present_mode = [wgpu::PresentMode::Mailbox, wgpu::PresentMode::Immediate]
            .into_iter()
            .find(|m| caps.present_modes.contains(m))
            .unwrap_or(wgpu::PresentMode::Fifo);
        if caps.alpha_modes.contains(&wgpu::CompositeAlphaMode::Opaque) {
            config.alpha_mode = wgpu::CompositeAlphaMode::Opaque;
        }
        surface.configure(&self.renderer.device, &config);
        Some(Screen { surface, config })
    }

    /// For the Info window.
    pub fn name(&self) -> String {
        let info = self.adapter.get_info();
        format!("{} ({:?})", info.name, info.backend)
    }

    /// The largest picture, either way, that can be handed to the GPU.
    pub fn largest_texture(&self) -> u32 {
        self.renderer.device.limits().max_texture_dimension_2d
    }

    /// Show one frame. `Ok(false)` if the window could not take it just now;
    /// `Err` means give up on the GPU.
    pub fn draw(
        &mut self,
        screen: &mut Screen,
        (width, height): (u32, u32),
        overlay: &[u32],
        layer: Option<&Layer>,
        before_present: impl FnOnce(),
    ) -> Result<bool, ()> {
        if (screen.config.width, screen.config.height) != (width, height) {
            screen.config.width = width;
            screen.config.height = height;
            screen
                .surface
                .configure(&self.renderer.device, &screen.config);
        }
        let mut texture = screen.surface.get_current_texture();
        if matches!(
            texture,
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost
        ) {
            screen
                .surface
                .configure(&self.renderer.device, &screen.config);
            texture = screen.surface.get_current_texture();
        }
        let texture = match texture {
            wgpu::CurrentSurfaceTexture::Success(t)
            | wgpu::CurrentSurfaceTexture::Suboptimal(t) => t,
            wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded => {
                return Ok(false)
            }
            _ => return Err(()),
        };
        let view = texture.texture.create_view(&Default::default());
        self.renderer.render(&view, (width, height), overlay, layer);
        if self.renderer.failed.load(Ordering::Relaxed) {
            return Err(());
        }
        before_present();
        self.renderer.queue.present(texture);
        Ok(true)
    }
}

fn instance(mut descriptor: wgpu::InstanceDescriptor) -> wgpu::Instance {
    descriptor.backends = wgpu::Backends::VULKAN | wgpu::Backends::GL;
    // Also offer drivers that have not passed Vulkan's full test suite, such
    // as Mesa's for Intel Haswell (Macs of 2013 to 2015). What is asked of
    // them here is small, and `the_gpu_draws_what_the_cpu_would` checks it.
    // OpenGL is no substitute there: the library cannot use it on Wayland.
    descriptor.flags |= wgpu::InstanceFlags::ALLOW_UNDERLYING_NONCOMPLIANT_ADAPTER;
    wgpu::Instance::new(descriptor.with_env())
}

/// The best GPU that will actually start. The library's own choice can be a
/// software renderer while a real GPU is reachable through the other API.
fn choose(
    instance: &wgpu::Instance,
    surface: Option<&wgpu::Surface>,
) -> Option<(wgpu::Adapter, Renderer)> {
    use wgpu::DeviceType::{Cpu, DiscreteGpu, IntegratedGpu};
    // The integrated GPU is plenty, and does not wake a sleeping one.
    let first = match wgpu::PowerPreference::from_env() {
        Some(wgpu::PowerPreference::HighPerformance) => DiscreteGpu,
        _ => IntegratedGpu,
    };
    let backends = wgpu::Backends::VULKAN | wgpu::Backends::GL;
    let mut adapters = pollster::block_on(instance.enumerate_adapters(backends));
    adapters.retain(|a| {
        a.get_info().device_type != Cpu && surface.is_none_or(|s| a.is_surface_supported(s))
    });
    adapters.sort_by_key(|a| {
        let info = a.get_info();
        (
            info.device_type != first,
            info.backend != wgpu::Backend::Vulkan,
        )
    });
    adapters
        .into_iter()
        .find_map(|a| Renderer::new(&a, surface).map(|r| (a, r)))
}

/// Everything that does not depend on a window.
struct Renderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    format: wgpu::TextureFormat,
    pipeline: wgpu::RenderPipeline,
    bindings: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    uniforms: wgpu::Buffer,
    overlay: Option<wgpu::Texture>,
    /// The picture last uploaded, and its texture.
    picture: Option<(Option<Arc<Image>>, wgpu::Texture)>,
    failed: Arc<AtomicBool>,
}

fn texture(
    device: &wgpu::Device,
    format: wgpu::TextureFormat,
    (width, height): (u32, u32),
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: None,
    })
}

fn upload(queue: &wgpu::Queue, texture: &wgpu::Texture, bytes: &[u8]) {
    let size = texture.size();
    queue.write_texture(
        texture.as_image_copy(),
        bytes,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(size.width * 4),
            rows_per_image: None,
        },
        size,
    );
}

impl Renderer {
    fn new(adapter: &wgpu::Adapter, surface: Option<&wgpu::Surface>) -> Option<Renderer> {
        let format = match surface {
            // A plain format, so colour values pass through untouched.
            Some(s) => s
                .get_capabilities(adapter)
                .formats
                .into_iter()
                .find(|f| f.remove_srgb_suffix() == *f)?,
            None => wgpu::TextureFormat::Bgra8Unorm,
        };
        let limits = wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits());
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            required_limits: limits,
            ..Default::default()
        }))
        .ok()?;
        // The default handler would end the program.
        let failed = Arc::new(AtomicBool::new(false));
        let flag = failed.clone();
        device.on_uncaptured_error(Arc::new(move |e: wgpu::Error| {
            eprintln!("xvr: GPU error, drawing with the CPU instead: {e}");
            flag.store(true, Ordering::Relaxed);
        }));

        let shader = device.create_shader_module(wgpu::include_wgsl!("gpu.wgsl"));
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty,
            count: None,
        };
        let image = wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        };
        let bindings = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[
                entry(
                    0,
                    wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                ),
                entry(1, image),
                entry(2, image),
                entry(
                    3,
                    wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                ),
            ],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&bindings)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: None,
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vertex"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fragment"),
                compilation_options: Default::default(),
                targets: &[Some(format.into())],
            }),
            multiview_mask: None,
            cache: None,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: 32,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        (!failed.load(Ordering::Relaxed)).then_some(Renderer {
            device,
            queue,
            format,
            pipeline,
            bindings,
            sampler,
            uniforms,
            overlay: None,
            picture: None,
            failed,
        })
    }

    /// Upload the picture, unless it is the one already there.
    fn picture(&mut self, image: Option<&Arc<Image>>) -> &wgpu::Texture {
        let current = self.picture.as_ref().is_some_and(|(had, _)| {
            match (had, image) {
                (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                // Frames with no picture can use whatever is there.
                (_, None) => true,
                (None, Some(_)) => false,
            }
        });
        if !current {
            self.picture = None;
        }
        let (device, queue) = (&self.device, &self.queue);
        &self
            .picture
            .get_or_insert_with(|| {
                let size = image.map_or((1, 1), |i| (i.width(), i.height()));
                let t = texture(device, wgpu::TextureFormat::Rgba8Unorm, size);
                let rgba: Vec<[u8; 4]> = match image {
                    Some(i) => i.pixels().iter().map(|&[r, g, b]| [r, g, b, 255]).collect(),
                    None => vec![[0; 4]],
                };
                upload(queue, &t, rgba.as_flattened());
                (image.cloned(), t)
            })
            .1
    }

    fn render(
        &mut self,
        target: &wgpu::TextureView,
        size: (u32, u32),
        overlay: &[u32],
        layer: Option<&Layer>,
    ) {
        if self
            .overlay
            .as_ref()
            .is_none_or(|t| (t.width(), t.height()) != size)
        {
            // Matches `0x??RRGGBB` words as they lie in memory.
            self.overlay = Some(texture(&self.device, wgpu::TextureFormat::Bgra8Unorm, size));
        }
        let uniforms: [f32; 8] = layer.map_or([0.0, 0.0, 1.0, 1.0, 1.0, 1.0, 0.0, 0.0], |l| {
            [
                l.x as f32,
                l.y as f32,
                l.w as f32,
                l.h as f32,
                l.image.width() as f32,
                l.image.height() as f32,
                f32::from(u8::from(l.nearest)),
                0.0,
            ]
        });
        self.queue
            .write_buffer(&self.uniforms, 0, bytemuck::cast_slice(&uniforms));
        let picture = self
            .picture(layer.map(|l| &l.image))
            .create_view(&Default::default());
        let Some(top) = &self.overlay else { return };
        upload(&self.queue, top, bytemuck::cast_slice(overlay));
        let top = top.create_view(&Default::default());
        let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.bindings,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.uniforms.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&top),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&picture),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        });
        let mut encoder = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.draw(0..3, 0..1);
        }
        self.queue.submit([encoder.finish()]);
    }
}

#[cfg(test)]
mod tests {
    use xv_core::{resample, Filter, Region};
    use xv_ui::canvas::HOLE;

    use super::*;

    /// A renderer on every real GPU, through every API that offers it: a
    /// window may use a different one from the first choice off screen.
    fn headless() -> Vec<Renderer> {
        let instance = instance(wgpu::InstanceDescriptor::new_without_display_handle());
        let backends = wgpu::Backends::VULKAN | wgpu::Backends::GL;
        pollster::block_on(instance.enumerate_adapters(backends))
            .into_iter()
            .filter(|a| a.get_info().device_type != wgpu::DeviceType::Cpu)
            .filter_map(|a| {
                let info = a.get_info();
                eprintln!("testing on {} ({:?})", info.name, info.backend);
                Renderer::new(&a, None)
            })
            .collect()
    }

    /// Render off screen and read the result back as `0x00RRGGBB` words.
    fn frame(r: &mut Renderer, (w, h): (u32, u32), overlay: &[u32], layer: &Layer) -> Vec<u32> {
        let target = r.device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: r.format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        r.render(
            &target.create_view(&Default::default()),
            (w, h),
            overlay,
            Some(layer),
        );
        let row = (w * 4).next_multiple_of(256);
        let buffer = r.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: u64::from(row * h),
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut encoder = r.device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            target.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row),
                    rows_per_image: None,
                },
            },
            target.size(),
        );
        r.queue.submit([encoder.finish()]);
        buffer.map_async(wgpu::MapMode::Read, .., |mapped| mapped.unwrap());
        r.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let bytes = buffer.get_mapped_range(..).unwrap();
        assert!(!r.failed.load(Ordering::Relaxed));
        bytes
            .chunks(row as usize)
            .flat_map(|line| line[..w as usize * 4].chunks(4))
            .map(|p| u32::from_le_bytes([p[0], p[1], p[2], 0]))
            .collect()
    }

    fn channels(p: u32) -> [u8; 3] {
        [(p >> 16) as u8, (p >> 8) as u8, p as u8]
    }

    #[test]
    fn the_gpu_draws_what_the_cpu_would() {
        let renderers = headless();
        if renderers.is_empty() {
            eprintln!("no GPU here; nothing to check");
        }
        let image = Arc::new(Image::from_fn(96, 64, |x, y| {
            [
                (x * 2) as u8,
                (y * 3) as u8,
                if (x / 8 + y / 8) % 2 == 0 { 220 } else { 20 },
            ]
        }));
        let whole = Region {
            x: 0.0,
            y: 0.0,
            w: 96.0,
            h: 64.0,
        };
        for mut r in renderers {
            // Actual size, shrunk and enlarged, smooth and blocky.
            for (w, h, nearest) in [
                (96, 64, false),
                (32, 16, false),
                (192, 128, true),
                (144, 96, false),
            ] {
                let layer = Layer {
                    image: image.clone(),
                    x: 0,
                    y: 0,
                    w: w.into(),
                    h: h.into(),
                    nearest,
                };
                let filter = if nearest {
                    Filter::Nearest
                } else {
                    Filter::Smooth
                };
                let want = resample(&image, whole, w, h, filter);
                let got = frame(&mut r, (w, h), &vec![HOLE; (w * h) as usize], &layer);
                let worst = want
                    .pixels()
                    .iter()
                    .zip(&got)
                    .flat_map(|(a, &b)| a.iter().zip(channels(b)).map(|(a, b)| a.abs_diff(b)))
                    .max()
                    .unwrap_or(0);
                // Sampling differs a little from true area averaging at the edges
                // of the squares; exact cases must be exact.
                let allowed = if (w, h) == (96, 64) || nearest { 0 } else { 40 };
                assert!(worst <= allowed, "{w}x{h}: differs by {worst}");
            }
        }
    }

    #[test]
    fn the_interface_covers_the_picture_except_through_holes() {
        for mut r in headless() {
            let layer = Layer {
                image: Arc::new(Image::filled(4, 4, [10, 200, 30])),
                x: -2,
                y: -2,
                w: 8,
                h: 8,
                nearest: false,
            };
            let mut overlay = vec![0x00b2_c0dc; 16];
            overlay[5] = HOLE;
            let got = frame(&mut r, (4, 4), &overlay, &layer);
            assert_eq!(got[0], 0x00b2_c0dc);
            assert_eq!(channels(got[5]), [10, 200, 30]);
        }
    }
}
