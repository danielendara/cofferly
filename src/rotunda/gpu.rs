//! Draws the Rotunda chamber with wgpu: an offscreen scene pass, then a copy into egui's
//! own pass. It only reads an entry; `pedestal_at` is the only way from a pointer to a
//! pedestal, and it goes through `camera::pick`.

use std::future::Future;
use std::num::NonZeroU64;
use std::ops::Range;
use std::pin::pin;
use std::sync::{Arc, OnceLock};
use std::task::{Context, Poll, Waker};
use std::time::{Duration, Instant};

use eframe::egui;
use eframe::egui_wgpu::{self, wgpu, RenderState};
use zeroize::Zeroizing;

use super::camera::{pick, Camera, Mat4, EYE, HOLOGRAM_RADIUS};
use super::mesh::{self, Mesh, Vertex};
use super::model::{PedestalId, RotundaEntry, ALCOVES, OBJECTS};
use crate::story;

/// Sample count of egui's own pass. The window and the composite pipeline must agree on it.
pub const EGUI_MSAA: u16 = 0;

const SCENE_WGSL: &str = include_str!("scene.wgsl");
const BLIT_WGSL: &str = include_str!("blit.wgsl");
const COLOR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// Most pixels the offscreen image may have; larger views are scaled up from this.
const MAX_PIXELS: f32 = 1_400_000.0;

const ICON_SIZE: u32 = 72;
/// The texture layer of a cloaked placement, after one layer per object.
const CAPSULE_LAYER: u32 = OBJECTS;

const INSTANCE_SIZE: usize = 96;
/// The room, then the alcoves, the pedestals and the holograms.
const FIRST_ALCOVE: u32 = 1;
const FIRST_PEDESTAL: u32 = FIRST_ALCOVE + 12;
const FIRST_HOLOGRAM: u32 = FIRST_PEDESTAL + super::model::PEDESTALS;
const MAX_INSTANCES: usize = FIRST_HOLOGRAM as usize + super::model::K_MAX as usize;
const FRAME_SIZE: usize = 96;

const FLAG_HOVER: u32 = 1;
const FLAG_FOCUS: u32 = 2;
const FLAG_ALCOVE: u32 = 4;

/// Linear colours, in `ALCOVES` order.
const ALCOVE_TINTS: [[f32; 3]; ALCOVES.len()] = [
    [0.80, 0.36, 0.05],
    [0.03, 0.12, 0.50],
    [0.03, 0.36, 0.20],
    [0.45, 0.02, 0.05],
    [0.48, 0.52, 0.56],
    [0.22, 0.07, 0.46],
    [0.46, 0.17, 0.07],
    [0.72, 0.66, 0.50],
    [0.02, 0.34, 0.36],
    [0.66, 0.06, 0.03],
    [0.74, 0.50, 0.06],
    [0.08, 0.06, 0.32],
];
const ROOM_TINT: [f32; 3] = [0.24, 0.21, 0.18];
const TIER_TINTS: [[f32; 3]; 3] = [[0.52, 0.47, 0.40], [0.62, 0.57, 0.49], [0.72, 0.67, 0.58]];

/// Pedestals drawn highlighted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Marks {
    pub hover: Option<PedestalId>,
    pub focus: Option<PedestalId>,
}

/// The pedestal drawn at `pointer`. A shown object hides what is behind it from the pointer
/// as well as from view.
pub fn pedestal_at(camera: &Camera, pointer: [f32; 2], entry: &RotundaEntry) -> Option<PedestalId> {
    let filled: Vec<_> = PedestalId::all()
        .filter(|&at| entry.object_at(at).is_some())
        .collect();
    pick(&camera.ray_from_pointer(pointer)?, &filled)
}

/// Whether to draw in 3D on this adapter. `choice` overrides the default, which leaves
/// software adapters to the list.
pub fn wants_chamber(choice: Option<&str>, adapter: wgpu::DeviceType) -> bool {
    match choice.map(str::trim) {
        Some("gpu") => true,
        Some("list" | "painter") => false,
        _ => adapter != wgpu::DeviceType::Cpu,
    }
}

/// Healthy until the first error in one of our own graphics resources. It never recovers:
/// the list takes over for the rest of the run.
#[derive(Clone, Debug, Default)]
struct RenderHealth(Arc<OnceLock<String>>);

impl RenderHealth {
    fn fail(&self, reason: String) {
        // The first failure explains the later ones.
        let _ = self.0.set(reason);
    }

    fn failure(&self) -> Option<&str> {
        self.0.get().map(String::as_str)
    }
}

/// Polls once. On native targets wgpu's futures are ready as soon as they are returned.
fn ready<T>(future: impl Future<Output = T>) -> Option<T> {
    match pin!(future).poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(value) => Some(value),
        Poll::Pending => None,
    }
}

/// Runs `work` and returns the first error it caused on the device. An error outside these
/// scopes would end the process.
fn guarded<T>(device: &wgpu::Device, work: impl FnOnce() -> T) -> Result<T, String> {
    let scopes = [
        wgpu::ErrorFilter::Internal,
        wgpu::ErrorFilter::OutOfMemory,
        wgpu::ErrorFilter::Validation,
    ]
    .map(|filter| device.push_error_scope(filter));
    let value = work();
    let mut errors = scopes
        .into_iter()
        .rev()
        .map(|scope| scope_outcome(ready(scope.pop())))
        // Every scope is popped, innermost first, even after an error.
        .collect::<Vec<_>>()
        .into_iter();
    errors.try_for_each(|outcome| outcome)?;
    Ok(value)
}

/// A scope that has not reported yet counts as failed: nothing says its work succeeded.
fn scope_outcome<E: ToString>(polled: Option<Option<E>>) -> Result<(), String> {
    match polled {
        Some(None) => Ok(()),
        Some(Some(error)) => Err(error.to_string()),
        None => Err("the graphics device did not report a result".to_owned()),
    }
}

struct Instance {
    model: Mat4,
    tint: [f32; 3],
    layer: u32,
    flags: u32,
    pedestal: u32,
}

impl Instance {
    fn write(&self, bytes: &mut Vec<u8>) {
        let floats = self.model.as_flattened().iter().chain(&self.tint);
        for value in floats.chain(&[1.0]) {
            bytes.extend(value.to_le_bytes());
        }
        for value in [self.layer, self.flags, self.pedestal, 0] {
            bytes.extend(value.to_le_bytes());
        }
    }
}

fn placed_at([x, y, z]: [f32; 3], [width, height]: [f32; 2]) -> Mat4 {
    [
        [width, 0.0, 0.0, 0.0],
        [0.0, height, 0.0, 0.0],
        [0.0, 0.0, width, 0.0],
        [x, y, z, 1.0],
    ]
}

/// Everything drawn in one frame, as instance bytes. While `peek` is false every filled
/// pedestal gets the same capsule, so the object never reaches the graphics adapter.
/// Holograms go last, far to near, because they blend over what is behind them.
fn pack_instances(entry: &RotundaEntry, peek: bool, marks: Marks) -> Zeroizing<Vec<u8>> {
    let mut bytes = Zeroizing::new(Vec::with_capacity(MAX_INSTANCES * INSTANCE_SIZE));
    let mut push = |model, tint, layer, flags, pedestal| {
        Instance {
            model,
            tint,
            layer,
            flags,
            pedestal,
        }
        .write(&mut bytes);
    };
    push(placed_at([0.0; 3], [1.0, 1.0]), ROOM_TINT, 0, 0, 0);
    for (at, tint) in PedestalId::all().step_by(3).zip(ALCOVE_TINTS) {
        let (sin, cos) = at.azimuth().sin_cos();
        let turned = [
            [cos, 0.0, -sin, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [sin, 0.0, cos, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ];
        push(turned, tint, 0, FLAG_ALCOVE, 0);
    }
    let flags = |at| {
        let mark = |marked, flag| if marked == Some(at) { flag } else { 0 };
        mark(marks.hover, FLAG_HOVER) | mark(marks.focus, FLAG_FOCUS)
    };
    for at in PedestalId::all() {
        let [x, height, z] = at.top_centre();
        let tint = TIER_TINTS[usize::from(at.tier())];
        let model = placed_at([x, 0.0, z], [1.0, height]);
        push(model, tint, 0, flags(at), u32::from(at.index()));
    }
    for tier in [2, 1, 0] {
        for at in PedestalId::all().filter(|at| at.tier() == tier) {
            let Some(object) = entry.object_at(at) else {
                continue;
            };
            let layer = if peek {
                u32::from(object.index())
            } else {
                CAPSULE_LAYER
            };
            let model = placed_at(at.hologram_centre(), [HOLOGRAM_RADIUS; 2]);
            push(model, [1.0; 3], layer, flags(at), u32::from(at.index()));
        }
    }
    bytes
}

fn frame_bytes(view_proj: &Mat4) -> Vec<u8> {
    let light = [0.35f32, 0.86, 0.37];
    let length = light.iter().map(|part| part * part).sum::<f32>().sqrt();
    view_proj
        .as_flattened()
        .iter()
        .copied()
        .chain(EYE)
        .chain([1.0])
        .chain(light.map(|part| part / length))
        .chain([0.0])
        .flat_map(f32::to_le_bytes)
        .collect()
}

/// One frame of the chamber.
pub struct ChamberFrame {
    view_proj: Mat4,
    size: [u32; 2],
    instances: Zeroizing<Vec<u8>>,
}

impl ChamberFrame {
    /// `None` while the view has no area. `size` is in physical pixels.
    pub fn new(
        camera: &Camera,
        size: [f32; 2],
        entry: &RotundaEntry,
        peek: bool,
        marks: Marks,
    ) -> Option<Self> {
        Some(Self {
            view_proj: camera.view_projection()?,
            size: image_size(size)?,
            instances: pack_instances(entry, peek, marks),
        })
    }

    fn holograms(&self) -> Range<u32> {
        let instances = u32::try_from(self.instances.len() / INSTANCE_SIZE).unwrap_or(0);
        FIRST_HOLOGRAM..instances.max(FIRST_HOLOGRAM)
    }
}

/// Whole pixels, scaled down evenly to `MAX_PIXELS`.
fn image_size([width, height]: [f32; 2]) -> Option<[u32; 2]> {
    let area = width * height;
    if !(width >= 1.0 && height >= 1.0 && area.is_finite()) {
        return None;
    }
    let scale = (MAX_PIXELS / area).sqrt().min(1.0);
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "checked above to be positive and finite, and far below u32::MAX"
    )]
    let whole = |length: f32| ((length * scale) as u32).max(1);
    Some([whole(width.round()), whole(height.round())])
}

/// Where a mesh lies in the shared vertex and index buffers.
struct Part {
    base_vertex: i32,
    indices: Range<u32>,
}

/// The offscreen image and everything of the same size.
struct Targets {
    size: [u32; 2],
    /// Only when the scene is drawn with several samples per pixel.
    multisampled: Option<wgpu::TextureView>,
    resolved: wgpu::TextureView,
    depth: wgpu::TextureView,
    composite: wgpu::BindGroup,
}

struct RotundaGpu {
    samples: u32,
    solid: wgpu::RenderPipeline,
    hologram: wgpu::RenderPipeline,
    composite: wgpu::RenderPipeline,
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    /// Room, alcove and pedestal.
    parts: [Part; 3],
    frame: wgpu::Buffer,
    instances: wgpu::Buffer,
    frame_group: wgpu::BindGroup,
    icon_group: wgpu::BindGroup,
    composite_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    targets: Option<Targets>,
}

fn filled_buffer(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    usage: wgpu::BufferUsages,
    bytes: &[u8],
) -> wgpu::Buffer {
    let buffer = empty_buffer(device, usage, bytes.len());
    queue.write_buffer(&buffer, 0, bytes);
    buffer
}

fn empty_buffer(device: &wgpu::Device, usage: wgpu::BufferUsages, size: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("rotunda"),
        size: size as u64,
        usage: usage | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

fn texture(
    device: &wgpu::Device,
    [width, height]: [u32; 2],
    layers: u32,
    samples: u32,
    format: wgpu::TextureFormat,
    usage: wgpu::TextureUsages,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("rotunda"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: layers,
        },
        mip_level_count: 1,
        sample_count: samples,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
    })
}

/// A texture binding and the sampler that goes with it.
fn image_layout(
    device: &wgpu::Device,
    dimension: wgpu::TextureViewDimension,
) -> wgpu::BindGroupLayout {
    let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty,
        count: None,
    };
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("rotunda image"),
        entries: &[
            entry(
                0,
                wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: dimension,
                    multisampled: false,
                },
            ),
            entry(
                1,
                wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            ),
        ],
    })
}

fn image_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    view: &wgpu::TextureView,
    sampler: &wgpu::Sampler,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("rotunda image"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
        ],
    })
}

/// What differs between the three pipelines.
struct PipelineKind<'a> {
    module: &'a wgpu::ShaderModule,
    layouts: &'a [Option<&'a wgpu::BindGroupLayout>],
    entry_points: [&'a str; 2],
    buffers: &'a [Option<wgpu::VertexBufferLayout<'a>>],
    cull: bool,
    /// Whether the scene's depth buffer is written; `None` for no depth buffer.
    depth_write: Option<bool>,
    samples: u32,
    format: wgpu::TextureFormat,
    blend: Option<wgpu::BlendState>,
}

fn pipeline(device: &wgpu::Device, kind: &PipelineKind<'_>) -> wgpu::RenderPipeline {
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("rotunda"),
        bind_group_layouts: kind.layouts,
        immediate_size: 0,
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(kind.entry_points[0]),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: kind.module,
            entry_point: Some(kind.entry_points[0]),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: kind.buffers,
        },
        primitive: wgpu::PrimitiveState {
            cull_mode: kind.cull.then_some(wgpu::Face::Back),
            ..wgpu::PrimitiveState::default()
        },
        depth_stencil: kind.depth_write.map(|write| wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: Some(write),
            depth_compare: Some(wgpu::CompareFunction::Less),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState {
            count: kind.samples,
            ..wgpu::MultisampleState::default()
        },
        fragment: Some(wgpu::FragmentState {
            module: kind.module,
            entry_point: Some(kind.entry_points[1]),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: kind.format,
                blend: kind.blend,
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

/// Builds the shared geometry buffers' contents.
fn pack_meshes(meshes: [Mesh; 3]) -> (Vec<u8>, Vec<u8>, [Part; 3]) {
    let (mut vertices, mut indices) = (Vec::new(), Vec::new());
    // Together the meshes have a few hundred vertices, far below any of these limits.
    let parts = meshes.map(|mesh| {
        let base = i32::try_from(vertices.len() / Vertex::SIZE).unwrap_or(i32::MAX);
        let start = u32::try_from(indices.len() / 4).unwrap_or(u32::MAX);
        vertices.extend(mesh.vertex_bytes());
        indices.extend(mesh.index_bytes());
        Part {
            base_vertex: base,
            indices: start..u32::try_from(indices.len() / 4).unwrap_or(u32::MAX),
        }
    });
    (vertices, indices, parts)
}

fn srgb_to_linear(value: u8) -> f32 {
    let value = f32::from(value) / 255.0;
    if value <= 0.040_45 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

/// A linear value as an sRGB byte.
fn linear_to_srgb(value: f32) -> u8 {
    let encoded = if value <= 0.003_130_8 {
        value * 12.92
    } else {
        1.055 * value.powf(1.0 / 2.4) - 0.055
    };
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to the range of a byte"
    )]
    let byte = (encoded.clamp(0.0, 1.0) * 255.0).round() as u8;
    byte
}

/// Multiplies colour by opacity in linear light, where the scene blends.
fn premultiplied([r, g, b, alpha]: [u8; 4]) -> [u8; 4] {
    let opacity = f32::from(alpha) / 255.0;
    let [r, g, b] = [r, g, b].map(|part| linear_to_srgb(srgb_to_linear(part) * opacity));
    [r, g, b, alpha]
}

/// The sealed capsule: an upright pill in two halves with a band between them.
fn capsule_icon() -> image::RgbaImage {
    image::RgbaImage::from_fn(ICON_SIZE, ICON_SIZE, |x, y| {
        let centred = |at: u32| (f64::from(at) + 0.5) - f64::from(ICON_SIZE) / 2.0;
        let (x, y) = (centred(x), centred(y));
        let distance = x.hypot((y.abs() - 13.0).max(0.0));
        if distance > 15.0 {
            image::Rgba([0, 0, 0, 0])
        } else if distance > 13.0 || y.abs() < 2.5 {
            image::Rgba([120, 78, 20, 255])
        } else if (-9.0..-5.0).contains(&x) {
            image::Rgba([255, 244, 214, 255])
        } else if y < 0.0 {
            image::Rgba([236, 178, 74, 255])
        } else {
            image::Rgba([214, 224, 222, 255])
        }
    })
}

/// Every layer of the icon texture in order, premultiplied. An icon that cannot be read is
/// left blank.
fn icon_layers() -> Vec<u8> {
    story::CATALOG
        .iter()
        .map(|(id, _)| crate::story_icon(id))
        .chain([Some(capsule_icon())])
        .flat_map(|icon| {
            let blank = || image::RgbaImage::new(ICON_SIZE, ICON_SIZE);
            icon.filter(|icon| icon.dimensions() == (ICON_SIZE, ICON_SIZE))
                .unwrap_or_else(blank)
                .pixels()
                .flat_map(|pixel| premultiplied(pixel.0))
                .collect::<Vec<_>>()
        })
        .collect()
}

fn icon_texture(device: &wgpu::Device, queue: &wgpu::Queue) -> wgpu::Texture {
    let icons = texture(
        device,
        [ICON_SIZE; 2],
        CAPSULE_LAYER + 1,
        1,
        COLOR_FORMAT,
        wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
    );
    queue.write_texture(
        icons.as_image_copy(),
        &icon_layers(),
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(ICON_SIZE * 4),
            rows_per_image: Some(ICON_SIZE),
        },
        icons.size(),
    );
    icons
}

impl RotundaGpu {
    /// `samples` is for the offscreen scene; `target` is the format of egui's own pass.
    fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        samples: u32,
        target: wgpu::TextureFormat,
        scene_wgsl: &str,
    ) -> Self {
        let shader = |label, source: &str| {
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(label),
                source: wgpu::ShaderSource::Wgsl(source.into()),
            })
        };
        let scene = shader("rotunda scene", scene_wgsl);
        let blit = shader("rotunda blit", BLIT_WGSL);

        let frame_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("rotunda frame"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: NonZeroU64::new(FRAME_SIZE as u64),
                },
                count: None,
            }],
        });
        let icon_layout = image_layout(device, wgpu::TextureViewDimension::D2Array);
        let composite_layout = image_layout(device, wgpu::TextureViewDimension::D2);

        let vertex_attributes = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3];
        let instance_attributes = wgpu::vertex_attr_array![
            2 => Float32x4, 3 => Float32x4, 4 => Float32x4, 5 => Float32x4,
            6 => Float32x4, 7 => Uint32x4
        ];
        let vertex_buffer = wgpu::VertexBufferLayout {
            array_stride: Vertex::SIZE as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &vertex_attributes,
        };
        let instance_buffer = wgpu::VertexBufferLayout {
            array_stride: INSTANCE_SIZE as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &instance_attributes,
        };
        let scene_layouts = [Some(&frame_layout), Some(&icon_layout)];
        let solid = pipeline(
            device,
            &PipelineKind {
                module: &scene,
                layouts: &scene_layouts,
                entry_points: ["vs_solid", "fs_solid"],
                buffers: &[Some(vertex_buffer), Some(instance_buffer.clone())],
                cull: true,
                depth_write: Some(true),
                samples,
                format: COLOR_FORMAT,
                blend: None,
            },
        );
        let hologram = pipeline(
            device,
            &PipelineKind {
                module: &scene,
                layouts: &scene_layouts,
                entry_points: ["vs_hologram", "fs_hologram"],
                buffers: &[Some(instance_buffer)],
                cull: false,
                depth_write: Some(false),
                samples,
                format: COLOR_FORMAT,
                blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
            },
        );
        let encode = if target.is_srgb() {
            "fs_linear"
        } else {
            "fs_encode"
        };
        let composite = pipeline(
            device,
            &PipelineKind {
                module: &blit,
                layouts: &[Some(&composite_layout)],
                entry_points: ["vs_blit", encode],
                buffers: &[],
                cull: false,
                depth_write: None,
                samples: if EGUI_MSAA == 0 {
                    1
                } else {
                    u32::from(EGUI_MSAA)
                },
                format: target,
                blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
            },
        );

        let (vertices, indices, parts) =
            pack_meshes([mesh::room(), mesh::alcove(), mesh::pedestal()]);
        let frame = empty_buffer(device, wgpu::BufferUsages::UNIFORM, FRAME_SIZE);
        let frame_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("rotunda frame"),
            layout: &frame_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: frame.as_entire_binding(),
            }],
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("rotunda"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..wgpu::SamplerDescriptor::default()
        });
        let icons = icon_texture(device, queue).create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..wgpu::TextureViewDescriptor::default()
        });
        Self {
            samples,
            solid,
            hologram,
            composite,
            vertices: filled_buffer(device, queue, wgpu::BufferUsages::VERTEX, &vertices),
            indices: filled_buffer(device, queue, wgpu::BufferUsages::INDEX, &indices),
            parts,
            instances: empty_buffer(
                device,
                wgpu::BufferUsages::VERTEX,
                MAX_INSTANCES * INSTANCE_SIZE,
            ),
            icon_group: image_group(device, &icon_layout, &icons, &sampler),
            frame,
            frame_group,
            composite_layout,
            sampler,
            targets: None,
        }
    }

    fn create_targets(&self, device: &wgpu::Device, size: [u32; 2]) -> Targets {
        let attachment = wgpu::TextureUsages::RENDER_ATTACHMENT;
        let view = |samples, format, usage| {
            texture(device, size, 1, samples, format, usage)
                .create_view(&wgpu::TextureViewDescriptor::default())
        };
        let resolved = view(
            1,
            COLOR_FORMAT,
            attachment | wgpu::TextureUsages::TEXTURE_BINDING,
        );
        Targets {
            size,
            multisampled: (self.samples > 1).then(|| view(self.samples, COLOR_FORMAT, attachment)),
            depth: view(self.samples, DEPTH_FORMAT, attachment),
            composite: image_group(device, &self.composite_layout, &resolved, &self.sampler),
            resolved,
        }
    }

    /// Records the scene pass in its own command buffer, so that a mistake in it cannot
    /// spoil egui's.
    fn draw_scene(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        frame: &ChamberFrame,
    ) -> wgpu::CommandBuffer {
        let targets = match self.targets.take() {
            Some(targets) if targets.size == frame.size => targets,
            _ => self.create_targets(device, frame.size),
        };
        queue.write_buffer(&self.frame, 0, &frame_bytes(&frame.view_proj));
        queue.write_buffer(&self.instances, 0, &frame.instances);

        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("rotunda scene"),
        });
        {
            let (view, resolve_target) = match &targets.multisampled {
                Some(view) => (view, Some(&targets.resolved)),
                None => (&targets.resolved, None),
            };
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("rotunda scene"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: if resolve_target.is_some() {
                            wgpu::StoreOp::Discard
                        } else {
                            wgpu::StoreOp::Store
                        },
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &targets.depth,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                ..wgpu::RenderPassDescriptor::default()
            });
            pass.set_bind_group(0, &self.frame_group, &[]);
            pass.set_bind_group(1, &self.icon_group, &[]);
            pass.set_pipeline(&self.solid);
            pass.set_vertex_buffer(0, self.vertices.slice(..));
            pass.set_vertex_buffer(1, self.instances.slice(..));
            pass.set_index_buffer(self.indices.slice(..), wgpu::IndexFormat::Uint32);
            let instances = [
                0..FIRST_ALCOVE,
                FIRST_ALCOVE..FIRST_PEDESTAL,
                FIRST_PEDESTAL..FIRST_HOLOGRAM,
            ];
            for (part, instances) in self.parts.iter().zip(instances) {
                pass.draw_indexed(part.indices.clone(), part.base_vertex, instances);
            }
            pass.set_pipeline(&self.hologram);
            pass.set_vertex_buffer(0, self.instances.slice(..));
            pass.draw(0..6, frame.holograms());
        }
        self.targets = Some(targets);
        encoder.finish()
    }

    fn draw_composite(&self, pass: &mut wgpu::RenderPass<'_>) {
        if let Some(targets) = &self.targets {
            pass.set_pipeline(&self.composite);
            pass.set_bind_group(0, &targets.composite, &[]);
            pass.draw(0..3, 0..1);
        }
    }
}

/// How long frames took, and what they drew.
#[derive(Clone, Copy, Debug)]
pub struct FrameTimes {
    size: [u32; 2],
    samples: u32,
    triangles: u32,
    /// Median time to pack a frame and record its commands.
    cpu: Duration,
    /// Median time from submitting the scene pass until the adapter finished it.
    gpu: Duration,
}

impl std::fmt::Display for FrameTimes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let [width, height] = self.size;
        write!(
            f,
            "{width}x{height}, {}x MSAA, {} triangles: cpu {:.3} ms, gpu {:.3} ms",
            self.samples,
            self.triangles,
            self.cpu.as_secs_f64() * 1e3,
            self.gpu.as_secs_f64() * 1e3,
        )
    }
}

fn median(mut times: Vec<Duration>) -> Duration {
    times.sort_unstable();
    times.get(times.len() / 2).copied().unwrap_or_default()
}

/// Draws `frames` frames one at a time, waiting for each. `frame` packs a new frame.
fn measure(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    gpu: &mut RotundaGpu,
    frames: u32,
    frame: impl Fn() -> Option<ChamberFrame>,
) -> Result<FrameTimes, String> {
    let (mut cpu, mut wait) = (Vec::new(), Vec::new());
    let mut drawn = None;
    // The first frames create textures and warm up the driver.
    for index in 0..frames + 3 {
        let started = Instant::now();
        let frame = frame().ok_or("the view has no area")?;
        let commands = guarded(device, || gpu.draw_scene(device, queue, &frame))?;
        let recorded = Instant::now();
        queue.submit([commands]);
        device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|err| err.to_string())?;
        if index >= 3 {
            cpu.push(recorded - started);
            wait.push(recorded.elapsed());
        }
        drawn = Some((frame.size, frame.holograms().len()));
    }
    let (size, holograms) = drawn.ok_or("no frame was drawn")?;
    let [room, alcove, pedestal] = [0, 1, 2].map(|i| gpu.parts[i].indices.len() / 3);
    let triangles = room + alcove * 12 + pedestal * 36 + holograms * 2;
    Ok(FrameTimes {
        size,
        samples: gpu.samples,
        triangles: u32::try_from(triangles).unwrap_or(u32::MAX),
        cpu: median(cpu),
        gpu: median(wait),
    })
}

/// The app's handle to the 3D view.
pub struct ChamberRenderer {
    /// `None` in tests that have no adapter; nothing is drawn then.
    state: Option<RenderState>,
    health: RenderHealth,
}

impl ChamberRenderer {
    /// Never fails: after an error `is_ready` is false.
    pub fn new(state: &RenderState) -> Self {
        let health = RenderHealth::default();
        let flags = state
            .adapter
            .get_texture_format_features(COLOR_FORMAT)
            .flags;
        let samples = if flags.sample_count_supported(4) {
            4
        } else {
            1
        };
        let created = guarded(&state.device, || {
            RotundaGpu::new(
                &state.device,
                &state.queue,
                samples,
                state.target_format,
                SCENE_WGSL,
            )
        });
        match created {
            Ok(gpu) => {
                state.renderer.write().callback_resources.insert(gpu);
            }
            Err(reason) => health.fail(reason),
        }
        Self {
            state: Some(state.clone()),
            health,
        }
    }

    #[cfg(test)]
    pub fn without_adapter() -> Self {
        Self {
            state: None,
            health: RenderHealth::default(),
        }
    }

    #[cfg(test)]
    pub fn fail_for_test(&self) {
        self.health.fail("test".to_owned());
    }

    pub fn is_ready(&self) -> bool {
        self.failure().is_none()
    }

    /// Why the 3D view stopped, for the capture log.
    pub fn failure(&self) -> Option<&str> {
        self.health.failure()
    }

    pub fn paint(&self, ctx: &egui::Context, rect: egui::Rect, frame: ChamberFrame) -> egui::Shape {
        egui_wgpu::Callback::new_paint_callback(
            rect,
            RotundaPaint {
                frame,
                health: self.health.clone(),
                ctx: ctx.clone(),
            },
        )
        .into()
    }

    /// Times the scene pass on this adapter, blocking until it is done. Capture mode only.
    pub fn measure(&self, frame: impl Fn() -> Option<ChamberFrame>) -> Result<String, String> {
        let state = self.state.as_ref().ok_or("no graphics adapter")?;
        let mut renderer = state.renderer.write();
        let gpu = renderer
            .callback_resources
            .get_mut::<RotundaGpu>()
            .ok_or("the 3D view is not ready")?;
        let times = measure(&state.device, &state.queue, gpu, 30, frame)?;
        let adapter = state.adapter.get_info();
        Ok(format!(
            "{} ({:?}): {times}",
            adapter.name, adapter.device_type
        ))
    }
}

/// One frame on its way through egui's renderer.
struct RotundaPaint {
    frame: ChamberFrame,
    health: RenderHealth,
    ctx: egui::Context,
}

impl egui_wgpu::CallbackTrait for RotundaPaint {
    fn prepare(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        _screen: &egui_wgpu::ScreenDescriptor,
        _encoder: &mut wgpu::CommandEncoder,
        resources: &mut egui_wgpu::CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        let Some(gpu) = resources.get_mut::<RotundaGpu>() else {
            return Vec::new();
        };
        match guarded(device, || gpu.draw_scene(device, queue, &self.frame)) {
            Ok(commands) => vec![commands],
            Err(reason) => {
                gpu.targets = None;
                self.health.fail(reason);
                // The next frame shows the list.
                self.ctx.request_repaint();
                Vec::new()
            }
        }
    }

    fn paint(
        &self,
        _info: egui::PaintCallbackInfo,
        pass: &mut wgpu::RenderPass<'static>,
        resources: &egui_wgpu::CallbackResources,
    ) {
        if let Some(gpu) = resources.get::<RotundaGpu>() {
            gpu.draw_composite(pass);
        }
    }
}

#[cfg(test)]
#[path = "gpu_tests.rs"]
mod tests;
