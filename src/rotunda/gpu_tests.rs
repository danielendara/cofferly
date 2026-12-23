use super::super::camera::Viewport;
use super::super::model::ObjectId;
use super::super::view::{select_view, View};
use super::*;
use std::sync::OnceLock;

const VIEWPORT: Viewport = Viewport {
    min: [0.0, 0.0],
    size: [512.0, 288.0],
};
const GOLDEN: [(u8, &str); 4] = [(35, "map"), (3, "fox"), (20, "acorn"), (11, "lantern")];

fn at(index: u8) -> PedestalId {
    PedestalId::new(index).unwrap()
}

fn entry(placements: &[(u8, &str)]) -> RotundaEntry {
    let mut entry = RotundaEntry::new(4).unwrap();
    for &(pedestal, id) in placements {
        entry
            .place(at(pedestal), ObjectId::from_id(id).unwrap())
            .unwrap();
    }
    entry
}

/// `(layer, flags, pedestal)` of every instance.
fn unpack(bytes: &[u8]) -> Vec<[u32; 3]> {
    assert_eq!(bytes.len() % INSTANCE_SIZE, 0);
    bytes
        .chunks(INSTANCE_SIZE)
        .map(|instance| {
            std::array::from_fn(|i| {
                let start = 80 + i * 4;
                u32::from_le_bytes(instance[start..start + 4].try_into().unwrap())
            })
        })
        .collect()
}

/// An adapter of this machine, or `None` where there is none, as on most CI runners.
fn device() -> Option<&'static (wgpu::Adapter, wgpu::Device, wgpu::Queue)> {
    static DEVICE: OnceLock<Option<(wgpu::Adapter, wgpu::Device, wgpu::Queue)>> = OnceLock::new();
    let device = DEVICE
        .get_or_init(|| {
            let instance =
                wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
            let options = wgpu::RequestAdapterOptions::default();
            let adapter = ready(instance.request_adapter(&options))?.ok()?;
            let limits = wgpu::Limits::downlevel_webgl2_defaults();
            let (device, queue) = ready(adapter.request_device(&wgpu::DeviceDescriptor {
                required_limits: limits,
                ..wgpu::DeviceDescriptor::default()
            }))?
            .ok()?;
            Some((adapter, device, queue))
        })
        .as_ref();
    if device.is_none() {
        println!("skipped: no graphics adapter");
    }
    device
}

fn samples(adapter: &wgpu::Adapter) -> u32 {
    let flags = adapter.get_texture_format_features(COLOR_FORMAT).flags;
    if flags.sample_count_supported(4) {
        4
    } else {
        1
    }
}

const TARGET: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// The finished frame through both passes, as RGBA rows.
fn render(gpu: &mut RotundaGpu, frame: &ChamberFrame) -> Vec<[u8; 4]> {
    let (_, device, queue) = device().unwrap();
    let [width, height] = frame.size;
    assert_eq!(width * 4 % 256, 0);
    guarded(device, || {
        let scene = gpu.draw_scene(device, queue, frame);
        let usage = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC;
        let target = texture(device, frame.size, 1, 1, TARGET, usage);
        let view = target.create_view(&wgpu::TextureViewDescriptor::default());
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: u64::from(width * height * 4),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations::default(),
            })],
            ..wgpu::RenderPassDescriptor::default()
        });
        gpu.draw_composite(&mut pass);
        drop(pass);
        encoder.copy_texture_to_buffer(
            target.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(width * 4),
                    rows_per_image: None,
                },
            },
            target.size(),
        );
        queue.submit([scene, encoder.finish()]);
        buffer.map_async(wgpu::MapMode::Read, .., Result::unwrap);
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        let bytes = buffer.get_mapped_range(..).unwrap();
        bytes.as_chunks::<4>().0.to_vec()
    })
    .unwrap()
}

fn new_gpu() -> Option<RotundaGpu> {
    let (adapter, device, queue) = device()?;
    let new = || RotundaGpu::new(device, queue, samples(adapter), TARGET, SCENE_WGSL);
    Some(guarded(device, new).unwrap())
}

#[test]
fn fb_07_shaders_pass_the_naga_validator() {
    use wgpu::naga::{front::wgsl, valid};
    for (name, source, entry_points) in [
        (
            "scene.wgsl",
            SCENE_WGSL,
            &["vs_solid", "fs_solid", "vs_hologram", "fs_hologram"][..],
        ),
        (
            "blit.wgsl",
            BLIT_WGSL,
            &["vs_blit", "fs_linear", "fs_encode"][..],
        ),
    ] {
        let module = wgsl::parse_str(source)
            .unwrap_or_else(|err| panic!("{name}: {}", err.emit_to_string(source)));
        valid::Validator::new(valid::ValidationFlags::all(), valid::Capabilities::empty())
            .validate(&module)
            .unwrap_or_else(|err| panic!("{name}: {err:?}"));
        let names: Vec<_> = module
            .entry_points
            .iter()
            .map(|e| e.name.as_str())
            .collect();
        assert_eq!(names, entry_points, "{name}");
        println!("{name}: valid, {names:?}");
    }
}

#[test]
fn pk_11_objects_reach_the_adapter_only_while_peeking() {
    let entry = entry(&GOLDEN);
    let first = FIRST_HOLOGRAM as usize;
    let cloaked = unpack(&pack_instances(&entry, false, Marks::default()));
    assert_eq!(cloaked.len(), first + 4);
    assert!(cloaked[first..].iter().all(|[layer, ..]| *layer == 30));

    let peeking = unpack(&pack_instances(&entry, true, Marks::default()));
    for [layer, _, pedestal] in &peeking[first..] {
        let object = entry
            .object_at(at(u8::try_from(*pedestal).unwrap()))
            .unwrap();
        assert_eq!(*layer, u32::from(object.index()));
    }

    // Cloaked bytes depend on where objects stand, never on which ones they are.
    let other = self::entry(&[(3, "key"), (11, "sun"), (20, "hat"), (35, "cat")]);
    assert!(
        pack_instances(&entry, false, Marks::default())
            == pack_instances(&other, false, Marks::default())
    );
    assert!(
        pack_instances(&entry, true, Marks::default())
            != pack_instances(&other, true, Marks::default())
    );
}

#[test]
fn instances_are_marked_ordered_far_to_near_and_never_reallocated() {
    let marks = Marks {
        hover: Some(at(3)),
        focus: Some(at(5)),
    };
    let entry = entry(&[(3, "fox"), (5, "map"), (4, "sun")]);
    let bytes = pack_instances(&entry, false, marks);
    assert_eq!(bytes.capacity(), MAX_INSTANCES * INSTANCE_SIZE);
    let instances = unpack(&bytes);
    let (solid, holograms) = instances.split_at(FIRST_HOLOGRAM as usize);
    assert_eq!(
        holograms,
        [[30, FLAG_FOCUS, 5], [30, 0, 4], [30, FLAG_HOVER, 3]]
    );
    let marked: Vec<_> = solid[FIRST_PEDESTAL as usize..]
        .iter()
        .filter(|[_, flags, _]| *flags != 0)
        .collect();
    assert_eq!(marked, [&[0, FLAG_HOVER, 3], &[0, FLAG_FOCUS, 5]]);
}

#[test]
fn ct_5_pointer_path_gives_the_golden_canonical() {
    let viewport = Viewport {
        min: [120.0, 80.0],
        size: [558.0, 330.0],
    };
    let mut entry = RotundaEntry::new(4).unwrap();
    for (index, id) in GOLDEN {
        let target = at(index);
        let camera = Camera::new(target.azimuth() + 0.2, 0.05, viewport);
        let pointer = camera.project(target.top_centre()).unwrap();
        let picked = pedestal_at(&camera, pointer, &entry);
        assert_eq!(picked, Some(target));
        println!("pointer {pointer:?} -> {}", target.name());
        entry
            .place(picked.unwrap(), ObjectId::from_id(id).unwrap())
            .unwrap();
    }
    let sealed = entry.seal().unwrap();
    assert_eq!(*sealed, *super::super::encode(4, &GOLDEN).unwrap());
    println!("3D pointer path seals the same canonical as the model");
}

/// The part of an empty pedestal that shows with `front` filled, over a fine grid of rays.
fn visible_share(target: PedestalId, front: &RotundaEntry, camera: &Camera) -> f32 {
    let empty = RotundaEntry::new(4).unwrap();
    let (mut alone, mut shown) = (0u16, 0u16);
    for y in 0..288u16 {
        for x in 0..512u16 {
            let pointer = [f32::from(x) + 0.5, f32::from(y) + 0.5];
            if pedestal_at(camera, pointer, &empty) == Some(target) {
                alone += 1;
                shown += u16::from(pedestal_at(camera, pointer, front) == Some(target));
            }
        }
    }
    f32::from(shown) / f32::from(alone)
}

#[test]
fn a_sealed_front_pedestal_takes_the_pointer_from_what_it_hides() {
    let front = entry(&[(3, "fox"), (4, "sun")]);
    let empty = RotundaEntry::new(4).unwrap();
    let facing = Camera::new(at(3).azimuth(), 0.0, VIEWPORT);
    for (hidden, shown_instead) in [(4, 3), (5, 4)] {
        let pointer = facing.project(at(hidden).top_centre()).unwrap();
        assert_eq!(pedestal_at(&facing, pointer, &empty), Some(at(hidden)));
        assert_eq!(
            pedestal_at(&facing, pointer, &front),
            Some(at(shown_instead))
        );
    }
    // An object of its own puts a pedestal back within reach.
    let own = facing.project(at(4).hologram_centre()).unwrap();
    assert_eq!(pedestal_at(&facing, own, &front), Some(at(4)));

    let altar = visible_share(at(4), &entry(&[(3, "fox")]), &facing);
    let spire = visible_share(at(5), &front, &facing);
    println!("still visible: Altar {altar:.3}, Spire {spire:.3}");
    assert!(altar < 0.15 && spire < 0.05);
}

/// The eye turns in place, so looking elsewhere cannot uncover a pedestal. The rows beside
/// the chamber are what always reaches it.
#[test]
fn turning_never_changes_which_pedestal_a_point_belongs_to() {
    let front = entry(&[(3, "fox"), (4, "sun")]);
    for target in [at(3), at(4), at(5)] {
        for point in [target.top_centre(), target.hologram_centre()] {
            let seen = |yaw: f32, pitch: f32| {
                let yaw = target.azimuth() + yaw.to_radians();
                let camera = Camera::new(yaw, pitch.to_radians(), VIEWPORT);
                pedestal_at(&camera, camera.project(point).unwrap(), &front)
            };
            for (yaw, pitch) in [(-35.0, 0.0), (20.0, 20.0), (40.0, -10.0)] {
                assert_eq!(seen(yaw, pitch), seen(0.0, 0.0), "{}", target.name());
            }
        }
    }
}

#[test]
fn images_keep_their_shape_within_the_pixel_limit() {
    assert_eq!(image_size([558.4, 330.0]), Some([558, 330]));
    let [width, height] = image_size([3840.0, 2160.0]).unwrap();
    assert!(width * height <= 1_400_000 && width * height > 1_390_000);
    assert!((f64::from(width) / f64::from(height) - 16.0 / 9.0).abs() < 0.01);
    for size in [
        [0.0, 10.0],
        [10.0, 0.4],
        [f32::NAN, 10.0],
        [f32::INFINITY, 1.0],
    ] {
        assert_eq!(image_size(size), None);
    }
}

#[test]
fn every_icon_layer_is_filled_and_premultiplied() {
    let layers = icon_layers();
    let layer_size = (ICON_SIZE * ICON_SIZE * 4) as usize;
    assert_eq!(layers.len(), 31 * layer_size);
    for (index, layer) in layers.chunks(layer_size).enumerate() {
        assert!(layer.iter().any(|byte| *byte > 0), "layer {index} is blank");
    }
    assert_eq!(premultiplied([200, 100, 50, 255]), [200, 100, 50, 255]);
    assert_eq!(premultiplied([200, 100, 50, 0]), [0, 0, 0, 0]);
    // Half of full linear light is 188 in sRGB.
    assert_eq!(premultiplied([255, 0, 0, 128]), [188, 0, 0, 128]);
}

#[test]
fn health_keeps_the_first_failure_and_scopes_report_errors() {
    let health = RenderHealth::default();
    assert_eq!(health.failure(), None);
    let shared = health.clone();
    shared.fail("first".to_owned());
    shared.fail("second".to_owned());
    assert_eq!(health.failure(), Some("first"));

    assert_eq!(scope_outcome::<String>(Some(None)), Ok(()));
    assert_eq!(scope_outcome(Some(Some("bad"))), Err("bad".to_owned()));
    assert!(scope_outcome::<String>(None).is_err());
    assert_eq!(ready(std::future::pending::<()>()), None);
}

#[test]
fn a_broken_shader_is_caught_and_the_device_stays_usable() {
    let Some((adapter, device, queue)) = device() else {
        return;
    };
    let broken = SCENE_WGSL.replace("fn fs_solid", "fn renamed");
    let result = guarded(device, || {
        RotundaGpu::new(device, queue, samples(adapter), TARGET, &broken)
    });
    println!("caught: {}", result.err().expect("an error is reported"));
    assert!(new_gpu().is_some());
}

#[test]
fn fb_04_a_broken_shader_leads_to_the_painter() {
    let Some((adapter, device, queue)) = device() else {
        return;
    };
    let broken = SCENE_WGSL.replace("fn fs_solid", "fn renamed");
    let health = RenderHealth::default();
    let built = guarded(device, || {
        RotundaGpu::new(device, queue, samples(adapter), TARGET, &broken)
    });
    if let Err(reason) = built {
        health.fail(reason);
    }
    let kind = Some(wgpu::DeviceType::DiscreteGpu);
    let view = select_view(None, kind, health.failure().is_none(), false);
    assert_eq!(view, View::Painter);
}

/// What the pointer picks at a sixteenth of a pixel's spacing around `centre`.
fn picks_within_a_pixel(
    camera: &Camera,
    centre: [f32; 2],
    entry: &RotundaEntry,
) -> Vec<Option<PedestalId>> {
    let offsets = || (-16..=16i8).map(|step| f32::from(step) / 16.0);
    offsets()
        .flat_map(|dy| offsets().map(move |dx| [centre[0] + dx, centre[1] + dy]))
        .map(|pointer| pedestal_at(camera, pointer, entry))
        .collect()
}

/// Highlights one pedestal at a time and compares the pixels that change with `pedestal_at`.
#[test]
fn drawn_pixels_belong_to_the_pedestal_the_pointer_picks() {
    let Some(mut gpu) = new_gpu() else {
        return;
    };
    let entry = entry(&[(3, "fox"), (4, "sun"), (6, "map")]);
    let camera = Camera::new(at(3).azimuth() + 0.15, 0.0, VIEWPORT);
    let mut frame = |hover| {
        let marks = Marks { hover, focus: None };
        let frame = ChamberFrame::new(&camera, VIEWPORT.size, &entry, false, marks).unwrap();
        render(&mut gpu, &frame)
    };
    let plain = frame(None);
    let picks: Vec<_> = (0..288u16)
        .flat_map(|y| (0..512u16).map(move |x| [f32::from(x) + 0.5, f32::from(y) + 0.5]))
        .map(|pointer| pedestal_at(&camera, pointer, &entry))
        .collect();
    let centre_of = |x: usize, y: usize| {
        let [x, y] = [x, y].map(|at| f32::from(u16::try_from(at).unwrap()) + 0.5);
        [x, y]
    };
    let (mut compared, mut slivers) = (0, 0);
    for target in (0..9).map(at) {
        let marked = frame(Some(target));
        for y in 1..287 {
            for x in 1..511 {
                let pixel = y * 512 + x;
                let mut around = [pixel - 513, pixel - 1, pixel + 511]
                    .into_iter()
                    .flat_map(|left| left..left + 3);
                if around.any(|near| picks[near] != picks[pixel]) {
                    // Outlines are smoothed.
                    continue;
                }
                let changed = plain[pixel]
                    .iter()
                    .zip(marked[pixel])
                    .any(|(a, b)| a.abs_diff(b) > 3);
                let picked = picks[pixel] == Some(target);
                compared += u32::from(picked);
                if changed != picked {
                    // Only a sliver thinner than a pixel may blend in here, so both answers
                    // must be found within a pixel's reach.
                    let near = picks_within_a_pixel(&camera, centre_of(x, y), &entry);
                    assert!(
                        near.contains(&Some(target)) && near.iter().any(|at| *at != Some(target)),
                        "{} at {x},{y}",
                        target.name()
                    );
                    slivers += 1;
                }
            }
        }
    }
    println!("{compared} highlighted pixels compared, {slivers} on slivers");
    assert!(compared > 5_000 && slivers < 50);
}

#[test]
fn a_resized_view_draws_and_frame_times_are_reported() {
    let Some(mut gpu) = new_gpu() else {
        return;
    };
    let (_, device, queue) = device().unwrap();
    let entry = entry(&GOLDEN);
    for size in [[256.0, 144.0], [320.0, 200.0]] {
        let viewport = Viewport {
            min: [0.0; 2],
            size,
        };
        let camera = Camera::new(1.0, 0.0, viewport);
        let times = measure(device, queue, &mut gpu, 3, || {
            ChamberFrame::new(&camera, size, &entry, false, Marks::default())
        })
        .unwrap();
        println!("{times}");
        assert_eq!(times.size, image_size(size).unwrap());
    }
}
