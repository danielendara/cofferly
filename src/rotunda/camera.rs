//! Camera, projection and analytic picking for the Rotunda chamber.
//!
//! World space is y-up and right-handed, in metres, with the origin at the centre of the
//! chamber floor. Screen positions are egui points. Picking is exact: a ray hits a pedestal
//! or it does not, and a near miss never selects the nearest one.

use super::model::PedestalId;

pub type Vec3 = [f32; 3];
/// Column-major, as shaders expect: `m[column][row]`.
pub type Mat4 = [[f32; 4]; 4];

/// Distance from the chamber axis and top height of each tier's pedestals.
const TIER_RADIUS: [f32; 3] = [5.2, 5.8, 6.4];
const TIER_HEIGHT: [f32; 3] = [0.6, 1.2, 1.8];
pub const PEDESTAL_RADIUS: f32 = 0.35;
/// Height of a hologram's centre above its pedestal's top.
const HOLOGRAM_LIFT: f32 = 0.45;
pub const HOLOGRAM_RADIUS: f32 = 0.40;

pub const EYE: Vec3 = [0.0, 1.5, 0.0];
const FOV_Y_DEGREES: f32 = 60.0;
const Z_NEAR: f32 = 0.05;
const Z_FAR: f32 = 50.0;
const PITCH_MIN_DEGREES: f32 = -10.0;
const PITCH_MAX_DEGREES: f32 = 20.0;
const DRAG_DEGREES_PER_POINT: f32 = 0.25;
const ALCOVE_DEGREES: f32 = 30.0;

/// Hits closer together than this count as a tie, which the lower pedestal index wins.
const TIE_EPSILON: f32 = 1e-5;

fn dot(a: Vec3, b: Vec3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn normalize(v: Vec3) -> Vec3 {
    let length = dot(v, v).sqrt();
    v.map(|part| part / length)
}

fn multiply(a: &Mat4, b: &Mat4) -> Mat4 {
    b.map(|column| transform(a, column))
}

pub(super) fn transform(m: &Mat4, v: [f32; 4]) -> [f32; 4] {
    std::array::from_fn(|row| (0..4).map(|column| m[column][row] * v[column]).sum())
}

// Where each pedestal stands.
impl PedestalId {
    /// Direction of the pedestal's alcove from the chamber axis, in radians.
    pub fn azimuth(self) -> f32 {
        (f32::from(self.alcove()) * ALCOVE_DEGREES).to_radians()
    }

    pub fn top_centre(self) -> Vec3 {
        let tier = usize::from(self.tier());
        let (sin, cos) = self.azimuth().sin_cos();
        [
            TIER_RADIUS[tier] * sin,
            TIER_HEIGHT[tier],
            TIER_RADIUS[tier] * cos,
        ]
    }

    pub fn hologram_centre(self) -> Vec3 {
        let [x, y, z] = self.top_centre();
        [x, y + HOLOGRAM_LIFT, z]
    }
}

/// The rectangle the chamber is drawn in, in points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Viewport {
    pub min: [f32; 2],
    pub size: [f32; 2],
}

/// A half-line in world space. `direction` has length 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ray {
    pub origin: Vec3,
    pub direction: Vec3,
}

/// A camera at the chamber's centre that turns but never moves. Angles are in radians.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    yaw: f32,
    pitch: f32,
    viewport: Viewport,
}

impl Camera {
    /// `pitch` is clamped to the allowed range.
    pub fn new(yaw: f32, pitch: f32, viewport: Viewport) -> Self {
        Self {
            yaw,
            pitch: pitch.clamp(
                PITCH_MIN_DEGREES.to_radians(),
                PITCH_MAX_DEGREES.to_radians(),
            ),
            viewport,
        }
    }

    pub fn yaw(&self) -> f32 {
        self.yaw
    }

    pub fn pitch(&self) -> f32 {
        self.pitch
    }

    /// The camera after dragging by `delta` points. The chamber follows the pointer.
    pub fn dragged(self, delta: [f32; 2]) -> Self {
        let [yaw, pitch] = delta.map(|points| (points * DRAG_DEGREES_PER_POINT).to_radians());
        Self::new(self.yaw + yaw, self.pitch + pitch, self.viewport)
    }

    /// The camera turned by whole alcoves, towards higher alcove numbers when positive.
    pub fn turned(self, alcoves: i8) -> Self {
        let turn = (f32::from(alcoves) * ALCOVE_DEGREES).to_radians();
        Self::new(self.yaw + turn, self.pitch, self.viewport)
    }

    /// Right, up and forward unit vectors.
    fn basis(&self) -> [Vec3; 3] {
        let (sin_yaw, cos_yaw) = self.yaw.sin_cos();
        let (sin_pitch, cos_pitch) = self.pitch.sin_cos();
        let forward = [sin_yaw * cos_pitch, sin_pitch, cos_yaw * cos_pitch];
        let right = normalize(cross(forward, [0.0, 1.0, 0.0]));
        [right, cross(right, forward), forward]
    }

    /// Width over height, or `None` while the viewport has no area.
    fn aspect(&self) -> Option<f32> {
        let [width, height] = self.viewport.size;
        (width > 0.0 && height > 0.0).then(|| width / height)
    }

    fn focal() -> f32 {
        1.0 / (FOV_Y_DEGREES.to_radians() / 2.0).tan()
    }

    /// World space to camera space.
    pub fn view(&self) -> Mat4 {
        let [r, u, f] = self.basis();
        [
            [r[0], u[0], -f[0], 0.0],
            [r[1], u[1], -f[1], 0.0],
            [r[2], u[2], -f[2], 0.0],
            [-dot(r, EYE), -dot(u, EYE), dot(f, EYE), 1.0],
        ]
    }

    /// Camera space to clip space, with depth from 0 (near) to 1 (far). `None` while the
    /// viewport has no area.
    pub fn projection(&self) -> Option<Mat4> {
        let focal = Self::focal();
        let depth = Z_FAR / (Z_NEAR - Z_FAR);
        Some([
            [focal / self.aspect()?, 0.0, 0.0, 0.0],
            [0.0, focal, 0.0, 0.0],
            [0.0, 0.0, depth, -1.0],
            [0.0, 0.0, Z_NEAR * depth, 0.0],
        ])
    }

    pub fn view_projection(&self) -> Option<Mat4> {
        Some(multiply(&self.projection()?, &self.view()))
    }

    /// Where a world position appears, in points. The result can be outside the viewport.
    /// `None` when the position is not in front of the camera.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "only tests need screen positions yet")
    )]
    pub fn project(&self, [x, y, z]: Vec3) -> Option<[f32; 2]> {
        let clip = transform(&self.view_projection()?, [x, y, z, 1.0]);
        let w = clip[3];
        if w < Z_NEAR {
            return None;
        }
        let Viewport { min, size } = self.viewport;
        Some([
            min[0] + (clip[0] / w + 1.0) / 2.0 * size[0],
            min[1] + (1.0 - clip[1] / w) / 2.0 * size[1],
        ])
    }

    /// The ray from the eye through a pointer position in points. `None` while the viewport
    /// has no area.
    pub fn ray_from_pointer(&self, pointer: [f32; 2]) -> Option<Ray> {
        let aspect = self.aspect()?;
        let focal = Self::focal();
        let Viewport { min, size } = self.viewport;
        let ndc_x = 2.0 * (pointer[0] - min[0]) / size[0] - 1.0;
        let ndc_y = 1.0 - 2.0 * (pointer[1] - min[1]) / size[1];
        let camera = normalize([ndc_x * aspect / focal, ndc_y / focal, -1.0]);
        let [r, u, f] = self.basis();
        Some(Ray {
            origin: EYE,
            direction: std::array::from_fn(|i| {
                camera[0] * r[i] + camera[1] * u[i] - camera[2] * f[i]
            }),
        })
    }
}

/// The nearest pedestal hit by `ray`, by its body, its top, or its hologram. `holograms`
/// lists the pedestals that currently show one; an empty pedestal has nothing above it to hit.
pub fn pick(ray: &Ray, holograms: &[PedestalId]) -> Option<PedestalId> {
    nearest(PedestalId::all().filter_map(|pedestal| {
        let hologram = holograms
            .contains(&pedestal)
            .then(|| hit_sphere(ray, pedestal.hologram_centre(), HOLOGRAM_RADIUS))
            .flatten();
        let distance = hit_pedestal(ray, pedestal.top_centre())
            .into_iter()
            .chain(hologram)
            .min_by(f32::total_cmp)?;
        Some((distance, pedestal))
    }))
}

/// The lowest pedestal among the hits that tie for nearest.
fn nearest(hits: impl Iterator<Item = (f32, PedestalId)>) -> Option<PedestalId> {
    let hits: Vec<_> = hits.collect();
    let least = hits
        .iter()
        .map(|&(distance, _)| distance)
        .min_by(f32::total_cmp)?;
    hits.iter()
        .filter(|(distance, _)| distance - least < TIE_EPSILON)
        .map(|&(_, pedestal)| pedestal)
        .min()
}

/// Both solutions of `a t^2 + b t + c = 0`, smaller first, for `a > 0`.
fn roots(a: f32, b: f32, c: f32) -> Option<[f32; 2]> {
    let discriminant = b * b - 4.0 * a * c;
    (a > 0.0 && discriminant >= 0.0).then(|| {
        let root = discriminant.sqrt();
        [(-b - root) / (2.0 * a), (-b + root) / (2.0 * a)]
    })
}

/// Distance to an upright cylinder from the floor up to `top`, including its top cap.
fn hit_pedestal(ray: &Ray, top: Vec3) -> Option<f32> {
    let [dx, dy, dz] = ray.direction;
    let (ox, oz) = (ray.origin[0] - top[0], ray.origin[2] - top[2]);
    let reach = PEDESTAL_RADIUS * PEDESTAL_RADIUS;
    let side = roots(
        dx * dx + dz * dz,
        2.0 * (ox * dx + oz * dz),
        ox * ox + oz * oz - reach,
    )
    .into_iter()
    .flatten()
    .filter(|t| (0.0..=top[1]).contains(&(ray.origin[1] + t * dy)));
    // A level ray divides by zero here; the result is not finite and the filter drops it.
    let cap = Some((top[1] - ray.origin[1]) / dy)
        .filter(|t| t.is_finite() && (ox + t * dx).powi(2) + (oz + t * dz).powi(2) <= reach);
    side.chain(cap).filter(|&t| t > 0.0).min_by(f32::total_cmp)
}

fn hit_sphere(ray: &Ray, centre: Vec3, radius: f32) -> Option<f32> {
    let offset: Vec3 = std::array::from_fn(|i| ray.origin[i] - centre[i]);
    roots(
        dot(ray.direction, ray.direction),
        2.0 * dot(offset, ray.direction),
        dot(offset, offset) - radius * radius,
    )?
    .into_iter()
    .find(|&t| t > 0.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::XorShift64;

    const VIEWPORT: Viewport = Viewport {
        min: [40.0, 90.0],
        size: [1080.0, 620.0],
    };

    fn pedestal(index: u8) -> PedestalId {
        PedestalId::new(index).unwrap()
    }

    fn assert_close(actual: &[f32], expected: &[f32], tolerance: f32) {
        assert_eq!(actual.len(), expected.len());
        for (a, e) in actual.iter().zip(expected) {
            assert!((a - e).abs() <= tolerance, "{actual:?} != {expected:?}");
        }
    }

    fn ray(origin: Vec3, direction: Vec3) -> Ray {
        Ray {
            origin,
            direction: normalize(direction),
        }
    }

    #[test]
    fn ct_2_projected_pedestal_tops_pick_the_same_pedestal() {
        let mut rng = XorShift64::new(0x0329_0011);
        let mut checked = 0;
        for target in PedestalId::all() {
            for _ in 0..64 {
                // Up to 60 degrees off centre, so the pedestal is always in front.
                let yaw = target.azimuth() + (rng.next_unit() * 120.0 - 60.0).to_radians();
                for pitch in [PITCH_MIN_DEGREES, PITCH_MAX_DEGREES] {
                    let camera = Camera::new(yaw, pitch.to_radians(), VIEWPORT);
                    let pointer = camera.project(target.top_centre()).unwrap();
                    let ray = camera.ray_from_pointer(pointer).unwrap();
                    assert_eq!(
                        pick(&ray, &[]),
                        Some(target),
                        "yaw {yaw}, pitch {pitch}, pointer {pointer:?}"
                    );
                    checked += 1;
                }
            }
        }
        assert_eq!(checked, 36 * 64 * 2);
    }

    #[test]
    fn ct_2_projected_holograms_pick_their_pedestal() {
        for target in PedestalId::all() {
            let camera = Camera::new(target.azimuth() + 0.3, 0.1, VIEWPORT);
            let pointer = camera.project(target.hologram_centre()).unwrap();
            let ray = camera.ray_from_pointer(pointer).unwrap();
            assert_eq!(pick(&ray, &[target]), Some(target));
        }
    }

    #[test]
    fn pedestals_behind_the_camera_do_not_project() {
        for target in PedestalId::all() {
            let camera = Camera::new(target.azimuth() + std::f32::consts::PI, 0.0, VIEWPORT);
            assert_eq!(camera.project(target.top_centre()), None);
        }
    }

    #[test]
    fn view_centre_ray_points_forward_and_screen_axes_match() {
        let camera = Camera::new(0.7, 0.2, VIEWPORT);
        let [right, up, forward] = camera.basis();
        let centre = [40.0 + 540.0, 90.0 + 310.0];
        let through = |pointer| camera.ray_from_pointer(pointer).unwrap().direction;
        assert_close(&through(centre), &forward, 1e-6);
        // Screen x grows to the right and screen y grows downwards.
        assert!(dot(through([centre[0] + 50.0, centre[1]]), right) > 0.0);
        assert!(dot(through([centre[0], centre[1] + 50.0]), up) < 0.0);
        // The top edge is half the field of view above the centre.
        let top = through([centre[0], 90.0]);
        assert!((dot(top, forward).acos().to_degrees() - 30.0).abs() < 1e-2);
    }

    #[test]
    fn view_and_projection_match_the_specified_matrices() {
        let camera = Camera::new(0.0, 0.0, VIEWPORT);
        // Facing +z from the eye: camera x is world -x, and camera z is world -z.
        let view = camera.view();
        assert_close(
            &transform(&view, [1.0, 2.0, 3.0, 1.0]),
            &[-1.0, 0.5, -3.0, 1.0],
            1e-6,
        );
        let projection = camera.projection().unwrap();
        let depth_at = |z: f32| {
            let clip = transform(&projection, [0.0, 0.0, -z, 1.0]);
            assert_eq!(clip[3], z);
            clip[2] / clip[3]
        };
        assert!(depth_at(Z_NEAR).abs() < 1e-6);
        assert!((depth_at(Z_FAR) - 1.0).abs() < 1e-6);
        let focal = 3.0f32.sqrt();
        assert_close(
            &[projection[0][0], projection[1][1]],
            &[focal * 620.0 / 1080.0, focal],
            1e-6,
        );
    }

    #[test]
    fn a_viewport_without_area_gives_no_ray_or_projection() {
        for size in [[0.0, 620.0], [1080.0, 0.0], [f32::NAN, 620.0]] {
            let camera = Camera::new(
                0.0,
                0.0,
                Viewport {
                    min: [0.0, 0.0],
                    size,
                },
            );
            assert_eq!(camera.ray_from_pointer([1.0, 1.0]), None);
            assert_eq!(camera.project([0.0, 1.5, 5.0]), None);
        }
    }

    #[test]
    fn orbit_input_turns_the_camera_and_clamps_pitch() {
        let camera = Camera::new(0.0, 0.0, VIEWPORT);
        let dragged = camera.dragged([40.0, 20.0]);
        assert_close(
            &[dragged.yaw().to_degrees(), dragged.pitch().to_degrees()],
            &[10.0, 5.0],
            1e-4,
        );
        let limits = [[0.0, 9_000.0], [0.0, -9_000.0]]
            .map(|delta| camera.dragged(delta).pitch().to_degrees());
        assert_close(&limits, &[20.0, -10.0], 1e-4);

        // Dragging right moves the chamber right on screen.
        let mark = [0.0, 1.5, 5.0];
        assert!(dragged.project(mark).unwrap()[0] > camera.project(mark).unwrap()[0]);

        // Turning by one alcove faces the next one.
        assert_close(&[camera.turned(1).yaw()], &[pedestal(3).azimuth()], 1e-6);
        assert_close(&[camera.turned(-1).yaw()], &[-pedestal(3).azimuth()], 1e-6);
    }

    #[test]
    fn misses_return_none() {
        let eye = EYE;
        // Straight up, straight down, over every pedestal, and between two alcoves.
        for direction in [
            [0.0, 1.0, 0.0],
            [0.0, -1.0, 0.0],
            [0.0, 1.0, 1.0],
            [15f32.to_radians().sin(), -0.1, 15f32.to_radians().cos()],
        ] {
            assert_eq!(pick(&ray(eye, direction), &[]), None, "{direction:?}");
        }
        // Everything is behind this ray, though the line through it meets pedestals.
        assert_eq!(pick(&ray([0.0, 0.3, 20.0], [0.0, 0.0, 1.0]), &[]), None);
        // Just past the edge of a body, the ray misses it.
        let beside = |x| pick(&ray([x, 0.3, 0.0], [0.0, 0.0, 1.0]), &[]);
        assert_eq!(beside(PEDESTAL_RADIUS - 1e-3), Some(pedestal(0)));
        assert_eq!(beside(PEDESTAL_RADIUS + 1e-3), None);
    }

    #[test]
    fn a_ray_from_above_hits_the_top_cap() {
        let above = ray([0.0, 5.0, 5.2], [0.0, -1.0, 0.0]);
        let distance = hit_pedestal(&above, pedestal(0).top_centre()).unwrap();
        assert!((distance - 4.4).abs() < 1e-5);
        assert_eq!(pick(&above, &[]), Some(pedestal(0)));
    }

    #[test]
    fn a_hologram_is_hit_only_while_shown_and_hides_what_is_behind_it() {
        // This ray to the Altar's top passes through the space above the Floor pedestal.
        let camera = Camera::new(0.0, 0.0, VIEWPORT);
        let pointer = camera.project(pedestal(1).top_centre()).unwrap();
        let ray = camera.ray_from_pointer(pointer).unwrap();
        assert_eq!(pick(&ray, &[]), Some(pedestal(1)));
        assert_eq!(pick(&ray, &[pedestal(1)]), Some(pedestal(1)));
        assert_eq!(pick(&ray, &[pedestal(0)]), Some(pedestal(0)));
    }

    #[test]
    fn ties_go_to_the_lower_pedestal_in_any_order() {
        let near = 5.0;
        let tied = near + TIE_EPSILON / 2.0;
        let apart = near + TIE_EPSILON * 10.0;
        let winner = |hits: [(f32, u8); 3]| {
            nearest(hits.into_iter().map(|(t, index)| (t, pedestal(index)))).unwrap()
        };
        assert_eq!(winner([(near, 9), (tied, 4), (apart, 1)]), pedestal(4));
        assert_eq!(winner([(apart, 1), (tied, 4), (near, 9)]), pedestal(4));
        assert_eq!(winner([(near, 4), (near, 9), (near, 7)]), pedestal(4));
        assert_eq!(nearest(std::iter::empty()), None);
    }
}
