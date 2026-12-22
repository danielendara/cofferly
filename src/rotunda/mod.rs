//! The Coffer Rotunda: 12 alcoves of 3 pedestals, holding a few catalog objects.
//!
//! `model` is the only definition of a layout and of how it becomes key input. `camera` maps
//! screen positions to pedestals, and `mesh` builds the chamber's geometry. All three are
//! pure, so every view of the Rotunda shares them and cannot disagree.
#![cfg_attr(
    not(test),
    expect(
        dead_code,
        unused_imports,
        reason = "no screen draws the chamber or generates a layout yet"
    )
)]

mod camera;
mod mesh;
mod model;

pub use camera::{pick, Camera, Ray, Viewport};
pub use mesh::{chamber, pedestal, Mesh, Vertex};
pub use model::{
    decode, encode, generate, Layout, ObjectId, PedestalId, RotundaEntry, ALCOVES, TIERS,
};

#[cfg(test)]
mod tests {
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

    #[test]
    fn re_exported_meshes_are_not_empty() {
        let scene: Mesh = chamber();
        let first: Vertex = scene.vertices[0];
        assert_eq!(first.position.len(), 3);
        assert!(!pedestal(PedestalId::new(0).unwrap()).indices.is_empty());
    }
}
