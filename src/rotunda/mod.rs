//! The Coffer Rotunda: 12 alcoves of 3 pedestals, holding a few catalog objects.
//!
//! `model` is the only definition of a layout and of how it becomes key input. `camera` maps
//! screen positions to pedestals, and `mesh` builds the chamber's geometry. All three are
//! pure, so every view of the Rotunda shares them and cannot disagree. `gpu` draws the
//! chamber in 3D and `painter` in 2.5D; both only read an entry. `select_view` chooses
//! between them and the list.

mod camera;
mod gpu;
mod mesh;
mod model;
mod painter;
mod view;

pub use camera::{Camera, Viewport};
pub use gpu::{capsule_icon, pedestal_at, ChamberFrame, ChamberRenderer, Marks, EGUI_MSAA};
#[cfg(test)]
pub use model::{decode, encode};
pub use model::{
    generate, Layout, ObjectId, PedestalId, RotundaEntry, ALCOVES, K_DEFAULT,
    MAX_ENROLLMENT_CANDIDATES, TIERS,
};
pub use painter::shapes as painter_shapes;
pub use view::{select_view, View};

#[cfg(test)]
mod tests {
    use super::camera::{pick, Ray};
    use super::*;

    #[test]
    fn re_exports_cover_a_pointer_to_canonical_round_trip() {
        let viewport = Viewport {
            min: [0.0, 0.0],
            size: [1280.0, 720.0],
        };
        let layout: Layout = generate(4).unwrap();
        let mut entry = RotundaEntry::new(4).unwrap();
        for &(target, object) in layout.placements() {
            let camera = Camera::new(target.azimuth(), 0.0, viewport);
            let pointer = camera.project(target.top_centre()).unwrap();
            let ray: Ray = camera.ray_from_pointer(pointer).unwrap();
            let picked: PedestalId = pick(&ray, &[]).unwrap();
            let object: ObjectId = ObjectId::from_id(object.id()).unwrap();
            entry.place(picked, object).unwrap();
        }
        let sealed = entry.seal().unwrap();
        assert!(sealed == layout.canonical().unwrap());
        assert!(decode(&sealed).unwrap() == layout);
        assert!(encode(4, &[]).is_err());
    }
}
