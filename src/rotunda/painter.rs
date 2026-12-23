//! The 2.5D view of the chamber, drawn with `egui::Painter` where the 3D one is not in use.
//!
//! It projects with `Camera::view_projection` and draws far to near. It has no hit testing of
//! its own: pointers go through `pedestal_at`, and so through `camera::pick`, exactly as in
//! the 3D view. It only reads an entry.

use std::f32::consts::{PI, TAU};

use eframe::egui::{self, pos2, Color32, Pos2, Rect, Shape, Stroke, TextureId};

use super::camera::{transform, Camera, Mat4, Vec3, EYE, HOLOGRAM_RADIUS, PEDESTAL_RADIUS};
use super::gpu::{Marks, ALCOVE_TINTS, TIER_TINTS};
use super::model::{ObjectId, PedestalId, RotundaEntry};
use crate::theme;

/// Nothing nearer to the eye's plane than this is drawn.
const NEAR: f32 = 0.05;
const WALL_RADIUS: f32 = 7.05;
const WALL_HEIGHT: f32 = 4.5;
const ALCOVE_HALF_DEGREES: f32 = 15.0;
const OPENING_HALF_DEGREES: f32 = 12.0;
const SPRING_HEIGHT: f32 = 2.6;
const ARCH_RISE: f32 = 1.1;
const ARCH_SEGMENTS: u16 = 12;
const PEDESTAL_SEGMENTS: u16 = 24;
const FLOOR_SEGMENTS: u16 = 48;

/// One thing standing in the chamber, drawn in order of its distance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Item {
    Pedestal(PedestalId),
    Hologram(PedestalId),
}

/// World space to points in `rect`.
struct Projector {
    view: Mat4,
    projection: Mat4,
    view_projection: Mat4,
    rect: Rect,
}

impl Projector {
    fn new(camera: &Camera, rect: Rect) -> Option<Self> {
        Some(Self {
            view: camera.view(),
            projection: camera.projection()?,
            view_projection: camera.view_projection()?,
            rect,
        })
    }

    fn screen(&self, [x, y, _, w]: [f32; 4]) -> Pos2 {
        pos2(
            self.rect.min.x + (x / w + 1.0) / 2.0 * self.rect.width(),
            self.rect.min.y + (1.0 - y / w) / 2.0 * self.rect.height(),
        )
    }

    /// A convex polygon on screen, without the part behind the eye.
    fn polygon(&self, corners: &[Vec3]) -> Vec<Pos2> {
        let clip: Vec<_> = corners
            .iter()
            .map(|&[x, y, z]| transform(&self.view_projection, [x, y, z, 1.0]))
            .collect();
        let mut kept = Vec::with_capacity(clip.len() + 1);
        for (&from, &to) in clip.iter().zip(clip.iter().cycle().skip(1)) {
            if from[3] >= NEAR {
                kept.push(self.screen(from));
            }
            if (from[3] >= NEAR) != (to[3] >= NEAR) {
                let along = (NEAR - from[3]) / (to[3] - from[3]);
                let cut = std::array::from_fn(|i| from[i] + along * (to[i] - from[i]));
                kept.push(self.screen(cut));
            }
        }
        kept
    }

    /// Distance in front of the eye, along the direction it looks.
    fn depth(&self, [x, y, z]: Vec3) -> f32 {
        -transform(&self.view, [x, y, z, 1.0])[2]
    }

    /// The square that a hologram of `HOLOGRAM_RADIUS` covers, facing the camera.
    fn billboard(&self, [x, y, z]: Vec3) -> Option<Rect> {
        let centre = transform(&self.view, [x, y, z, 1.0]);
        let mut side = centre;
        side[0] += HOLOGRAM_RADIUS;
        let [centre, side] = [centre, side].map(|at| transform(&self.projection, at));
        (centre[3] >= NEAR).then(|| {
            let centre = self.screen(centre);
            let half = self.screen(side).x - centre.x;
            Rect::from_center_size(centre, egui::Vec2::splat(2.0 * half))
        })
    }
}

/// Every pedestal and shown object, far to near. Equal distances put the lower pedestal last,
/// on top, which is the one `pick` gives a tie to.
fn draw_order(projector: &Projector, entry: &RotundaEntry) -> Vec<Item> {
    let mut items: Vec<_> = PedestalId::all()
        .flat_map(|at| {
            let [x, height, z] = at.top_centre();
            let pedestal = (projector.depth([x, height / 2.0, z]), Item::Pedestal(at));
            let hologram = entry.object_at(at).map(|_| {
                let depth = projector.depth(at.hologram_centre());
                (depth, Item::Hologram(at))
            });
            std::iter::once(pedestal).chain(hologram)
        })
        .collect();
    items.reverse();
    items.sort_by(|a, b| b.0.total_cmp(&a.0));
    items.into_iter().map(|(_, item)| item).collect()
}

/// A level circle around the axis through `centre`.
fn ring([x, _, z]: Vec3, y: f32, radius: f32, segments: u16) -> Vec<Vec3> {
    (0..segments)
        .map(|i| {
            let (sin, cos) = (f32::from(i) / f32::from(segments) * TAU).sin_cos();
            [x + radius * sin, y, z + radius * cos]
        })
        .collect()
}

/// Twice the signed area of the turn from `a` through `b` to `c`; positive is clockwise on
/// screen.
fn turn(a: Pos2, b: Pos2, c: Pos2) -> f32 {
    let (u, v) = (b - a, c - a);
    u.x * v.y - u.y * v.x
}

/// The clockwise convex hull, which for a cylinder's two rims is its outline.
fn hull(mut points: Vec<Pos2>) -> Vec<Pos2> {
    points.sort_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    let half = |points: &mut dyn Iterator<Item = &Pos2>| {
        let mut chain: Vec<Pos2> = Vec::new();
        for &point in points {
            while chain.len() >= 2
                && turn(chain[chain.len() - 2], chain[chain.len() - 1], point) <= 0.0
            {
                chain.pop();
            }
            chain.push(point);
        }
        chain.pop();
        chain
    };
    let mut outline = half(&mut points.iter());
    outline.extend(half(&mut points.iter().rev()));
    outline
}

fn filled(points: Vec<Pos2>, fill: Color32, stroke: Stroke) -> Option<Shape> {
    (points.len() >= 3).then(|| Shape::convex_polygon(points, fill, stroke))
}

/// A tint of the 3D scene, which is in linear light, dimmed by `light`.
fn shade([r, g, b]: [f32; 3], light: f32) -> Color32 {
    egui::Rgba::from_rgb(r * light, g * light, b * light).into()
}

/// The floor, the wall and the twelve arched alcoves.
fn room(projector: &Projector, shapes: &mut Vec<Shape>) {
    shapes.push(Shape::rect_filled(projector.rect, 0.0, theme::CHAMBER_DARK));
    let floor = ring([0.0; 3], 0.0, WALL_RADIUS, FLOOR_SEGMENTS);
    shapes.extend(filled(
        projector.polygon(&floor),
        theme::CHAMBER_FLOOR,
        Stroke::NONE,
    ));
    for (at, tint) in PedestalId::all().step_by(3).zip(ALCOVE_TINTS) {
        let on_wall = |degrees: f32, y: f32| {
            let (sin, cos) = (at.azimuth() + degrees.to_radians()).sin_cos();
            [WALL_RADIUS * sin, y, WALL_RADIUS * cos]
        };
        let (outer, inner) = (ALCOVE_HALF_DEGREES, OPENING_HALF_DEGREES);
        let wall = [
            on_wall(-outer, 0.0),
            on_wall(outer, 0.0),
            on_wall(outer, WALL_HEIGHT),
            on_wall(-outer, WALL_HEIGHT),
        ];
        shapes.extend(filled(
            projector.polygon(&wall),
            theme::CHAMBER_WALL,
            Stroke::new(1.0, theme::CHAMBER_DARK),
        ));
        let arch = (0..=ARCH_SEGMENTS).map(|i| {
            let angle = f32::from(i) / f32::from(ARCH_SEGMENTS) * PI;
            on_wall(
                -inner * angle.cos(),
                SPRING_HEIGHT + ARCH_RISE * angle.sin().max(0.0),
            )
        });
        let opening: Vec<_> = std::iter::once(on_wall(-inner, 0.0))
            .chain(arch)
            .chain([on_wall(inner, 0.0)])
            .collect();
        shapes.extend(filled(
            projector.polygon(&opening),
            shade(tint, 0.6),
            Stroke::new(1.5, shade(tint, 1.0)),
        ));
    }
}

fn pedestal(projector: &Projector, at: PedestalId, marks: Marks, shapes: &mut Vec<Shape>) {
    let top = at.top_centre();
    let tint = TIER_TINTS[usize::from(at.tier())];
    let outline = if marks.focus == Some(at) {
        Stroke::new(3.0, theme::CHAMBER_FOCUS)
    } else if marks.hover == Some(at) {
        Stroke::new(2.0, theme::CHAMBER_HOVER)
    } else {
        Stroke::new(1.0, theme::CHAMBER_DARK)
    };
    let upper = ring(top, top[1], PEDESTAL_RADIUS, PEDESTAL_SEGMENTS);
    let mut rims = projector.polygon(&ring(top, 0.0, PEDESTAL_RADIUS, PEDESTAL_SEGMENTS));
    rims.extend(projector.polygon(&upper));
    shapes.extend(filled(hull(rims), shade(tint, 0.55), outline));
    // A top above the eye cannot be seen.
    if EYE[1] > top[1] {
        let mut cap = projector.polygon(&upper);
        if cap.len() >= 3 && turn(cap[0], cap[1], cap[2]) < 0.0 {
            cap.reverse();
        }
        shapes.extend(filled(cap, shade(tint, 1.0), outline));
    }
}

/// The whole view inside `rect`, back to front. `icon` gives the texture for a shown object,
/// or for the sealed capsule when given `None`. While `peek` is false only the capsule is
/// ever asked for, so a cloaked frame holds nothing about which objects are placed.
pub fn shapes(
    camera: &Camera,
    rect: Rect,
    entry: &RotundaEntry,
    peek: bool,
    marks: Marks,
    icon: impl Fn(Option<ObjectId>) -> Option<TextureId>,
) -> Vec<Shape> {
    let mut shapes = Vec::new();
    let Some(projector) = Projector::new(camera, rect) else {
        return shapes;
    };
    room(&projector, &mut shapes);
    let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    for item in draw_order(&projector, entry) {
        match item {
            Item::Pedestal(at) => pedestal(&projector, at, marks, &mut shapes),
            Item::Hologram(at) => {
                let object = entry.object_at(at).filter(|_| peek);
                if let (Some(texture), Some(square)) =
                    (icon(object), projector.billboard(at.hologram_centre()))
                {
                    shapes.push(Shape::image(texture, square, whole, Color32::WHITE));
                }
            }
        }
    }
    shapes
}

#[cfg(test)]
#[path = "painter_tests.rs"]
mod tests;
