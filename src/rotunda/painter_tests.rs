use super::super::camera::Viewport;
use super::super::gpu::pedestal_at;
use super::*;
use crate::test_support::XorShift64;

const RECT: Rect = Rect {
    min: pos2(40.0, 90.0),
    max: pos2(598.0, 420.0),
};
const CAPSULE: TextureId = TextureId::User(1000);

fn at(index: u8) -> PedestalId {
    PedestalId::new(index).unwrap()
}

fn camera(yaw: f32, pitch: f32) -> Camera {
    let viewport = Viewport {
        min: RECT.min.into(),
        size: RECT.size().into(),
    };
    Camera::new(yaw, pitch, viewport)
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

fn icon(object: Option<ObjectId>) -> Option<TextureId> {
    Some(object.map_or(CAPSULE, |object| TextureId::User(u64::from(object.index()))))
}

/// Textures of the images drawn, in drawing order.
fn images(shapes: &[Shape]) -> Vec<TextureId> {
    shapes
        .iter()
        .filter_map(|shape| match shape {
            Shape::Mesh(mesh) => Some(mesh.texture_id),
            _ => None,
        })
        .collect()
}

#[test]
fn painted_pedestal_tops_and_holograms_pick_their_pedestal() {
    let mut rng = XorShift64::new(0x0334_0001);
    let empty = entry(&[]);
    for target in PedestalId::all() {
        for _ in 0..16 {
            let yaw = target.azimuth() + (rng.next_unit() * 50.0 - 25.0).to_radians();
            let camera = camera(yaw, 0.0);
            let projector = Projector::new(&camera, RECT).unwrap();
            let top = projector.polygon(&[target.top_centre()]);
            assert_eq!(
                pedestal_at(&camera, top[0].into(), &empty),
                Some(target),
                "yaw {yaw}"
            );
            // The middle of a drawn object is its pedestal, unless a nearer one covers it.
            let shown = entry(&[(target.index(), "fox")]);
            let square = projector.billboard(target.hologram_centre()).unwrap();
            assert_eq!(
                pedestal_at(&camera, square.center().into(), &shown),
                Some(target),
                "yaw {yaw}"
            );
        }
    }
}

#[test]
fn the_painter_projects_as_the_camera_does() {
    for target in PedestalId::all() {
        let camera = camera(target.azimuth() + 0.3, 0.1);
        let projector = Projector::new(&camera, RECT).unwrap();
        for point in [target.top_centre(), target.hologram_centre()] {
            let drawn = projector.polygon(&[point])[0];
            let expected = Pos2::from(camera.project(point).unwrap());
            assert!(drawn.distance(expected) < 1e-3, "{drawn:?} {expected:?}");
        }
    }
}

#[test]
fn drawing_goes_from_far_to_near() {
    let shown = entry(&[(0, "fox"), (1, "sun"), (2, "map")]);
    let camera = camera(0.0, 0.0);
    let projector = Projector::new(&camera, RECT).unwrap();
    let order = draw_order(&projector, &shown);
    assert_eq!(order.len(), 36 + 3);
    let depth = |item: &Item| match *item {
        Item::Pedestal(at) => {
            let [x, height, z] = at.top_centre();
            projector.depth([x, height / 2.0, z])
        }
        Item::Hologram(at) => projector.depth(at.hologram_centre()),
    };
    assert!(order
        .windows(2)
        .all(|pair| depth(&pair[0]) >= depth(&pair[1])));
    // In the faced alcove the Spire is drawn first and the Floor last.
    let place = |wanted| order.iter().position(|&item| item == wanted).unwrap();
    assert!(place(Item::Pedestal(at(2))) < place(Item::Pedestal(at(1))));
    assert!(place(Item::Pedestal(at(1))) < place(Item::Pedestal(at(0))));
}

#[test]
fn objects_are_drawn_only_while_peeking() {
    let shown = entry(&[(0, "fox"), (1, "sun")]);
    let camera = camera(0.0, 0.0);
    let draw = |peek| images(&shapes(&camera, RECT, &shown, peek, Marks::default(), icon));
    assert_eq!(draw(false), [CAPSULE, CAPSULE]);
    let fox = icon(ObjectId::from_id("fox")).unwrap();
    let sun = icon(ObjectId::from_id("sun")).unwrap();
    assert_eq!(draw(true), [sun, fox]);
    // A missing texture leaves its square blank and draws the rest.
    let none = shapes(&camera, RECT, &shown, true, Marks::default(), |_| None);
    assert!(images(&none).is_empty());
}

#[test]
fn every_direction_draws_finite_clockwise_polygons_and_marks_stand_out() {
    let empty = entry(&[]);
    for step in 0..24 {
        let yaw = f32::from(u8::try_from(step).unwrap()) / 24.0 * TAU;
        for pitch in [-0.17, 0.0, 0.35] {
            let drawn = shapes(
                &camera(yaw, pitch),
                RECT,
                &empty,
                false,
                Marks::default(),
                icon,
            );
            for shape in &drawn {
                let Shape::Path(path) = shape else { continue };
                assert!(path
                    .points
                    .iter()
                    .all(|p| p.x.is_finite() && p.y.is_finite()));
            }
            assert!(drawn.len() > 36, "yaw {yaw}, pitch {pitch}");
        }
    }
    let marked = |marks| {
        let drawn = shapes(&camera(0.0, 0.0), RECT, &empty, false, marks, icon);
        drawn
            .iter()
            .filter(|shape| {
                matches!(shape, Shape::Path(path)
                    if path.stroke.width > 1.5)
            })
            .count()
    };
    let plain = marked(Marks::default());
    let both = marked(Marks {
        hover: Some(at(0)),
        focus: Some(at(1)),
    });
    // Each has a body and a visible top.
    assert_eq!(both, plain + 4);
}

#[test]
fn a_view_without_area_draws_nothing() {
    let viewport = Viewport {
        min: [0.0; 2],
        size: [0.0; 2],
    };
    let camera = Camera::new(0.0, 0.0, viewport);
    let drawn = shapes(&camera, RECT, &entry(&[]), false, Marks::default(), icon);
    assert!(drawn.is_empty());
}
