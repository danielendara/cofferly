//! Procedural geometry for the Rotunda chamber, and its packing into vertex and index bytes.
//!
//! Triangles are counter-clockwise when seen from the side their normals face. How the
//! chamber looks is presentation only: nothing here affects a layout or its encoding.

use std::f32::consts::TAU;

use super::camera::{Vec3, PEDESTAL_RADIUS};
use super::model::PedestalId;

const CHAMBER_RADIUS: f32 = 7.5;
const CHAMBER_HEIGHT: f32 = 4.5;
/// Four sides per alcove.
const CHAMBER_SEGMENTS: u16 = 48;
const PEDESTAL_SEGMENTS: u16 = 24;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vertex {
    pub position: Vec3,
    /// Unit length.
    pub normal: Vec3,
}

impl Vertex {
    /// Packed size: six `f32` values, position then normal.
    pub const SIZE: usize = 24;
}

/// An indexed triangle list.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mesh {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
}

impl Mesh {
    /// Adds a convex polygon as a triangle fan, given counter-clockwise.
    fn polygon(&mut self, corners: &[Vertex]) {
        // Meshes here have a few thousand vertices, far below `u32::MAX`.
        let base = u32::try_from(self.vertices.len()).unwrap_or(u32::MAX);
        self.vertices.extend_from_slice(corners);
        for (second, _) in (base + 1..).zip(corners.iter().skip(2)) {
            self.indices.extend([base, second, second + 1]);
        }
    }

    /// Vertices as little-endian bytes, `Vertex::SIZE` each.
    pub fn vertex_bytes(&self) -> Vec<u8> {
        self.vertices
            .iter()
            .flat_map(|vertex| [vertex.position, vertex.normal])
            .flatten()
            .flat_map(f32::to_le_bytes)
            .collect()
    }

    /// Indices as little-endian `u32` bytes.
    pub fn index_bytes(&self) -> Vec<u8> {
        self.indices
            .iter()
            .flat_map(|index| index.to_le_bytes())
            .collect()
    }
}

/// Unit directions around the vertical axis, counter-clockwise seen from above. The last
/// repeats the first, so that adjacent pairs cover the whole circle.
fn circle(segments: u16) -> Vec<Vec3> {
    (0..=segments)
        .map(|i| {
            let angle = f32::from(i % segments) / f32::from(segments) * TAU;
            [angle.sin(), 0.0, angle.cos()]
        })
        .collect()
}

fn disc(mesh: &mut Mesh, centre: Vec3, radius: f32, segments: u16) {
    let rim: Vec<Vertex> = circle(segments)
        .iter()
        .take(usize::from(segments))
        .map(|side| Vertex {
            position: [
                centre[0] + radius * side[0],
                centre[1],
                centre[2] + radius * side[2],
            ],
            normal: [0.0, 1.0, 0.0],
        })
        .collect();
    mesh.polygon(&rim);
}

/// The floor and the surrounding wall, which faces inwards.
pub fn chamber() -> Mesh {
    let mut mesh = Mesh::default();
    disc(&mut mesh, [0.0; 3], CHAMBER_RADIUS, CHAMBER_SEGMENTS);
    for pair in circle(CHAMBER_SEGMENTS).windows(2) {
        let corner = |side: Vec3, y: f32| Vertex {
            position: [CHAMBER_RADIUS * side[0], y, CHAMBER_RADIUS * side[2]],
            normal: [-side[0], 0.0, -side[2]],
        };
        mesh.polygon(&[
            corner(pair[1], 0.0),
            corner(pair[0], 0.0),
            corner(pair[0], CHAMBER_HEIGHT),
            corner(pair[1], CHAMBER_HEIGHT),
        ]);
    }
    mesh
}

/// One pedestal in world space: the same cylinder that `camera::pick` tests. It has no
/// underside, because it stands on the floor.
pub fn pedestal(pedestal: PedestalId) -> Mesh {
    let top = pedestal.top_centre();
    let mut mesh = Mesh::default();
    disc(&mut mesh, top, PEDESTAL_RADIUS, PEDESTAL_SEGMENTS);
    for pair in circle(PEDESTAL_SEGMENTS).windows(2) {
        let corner = |side: Vec3, y: f32| Vertex {
            position: [
                top[0] + PEDESTAL_RADIUS * side[0],
                y,
                top[2] + PEDESTAL_RADIUS * side[2],
            ],
            normal: side,
        };
        mesh.polygon(&[
            corner(pair[0], 0.0),
            corner(pair[1], 0.0),
            corner(pair[1], top[1]),
            corner(pair[0], top[1]),
        ]);
    }
    mesh
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all_meshes() -> Vec<Mesh> {
        std::iter::once(chamber())
            .chain(PedestalId::all().map(pedestal))
            .collect()
    }

    #[test]
    fn triangles_are_valid_and_wind_towards_their_normals() {
        for mesh in all_meshes() {
            assert_eq!(mesh.indices.len() % 3, 0);
            for triangle in mesh.indices.chunks(3) {
                let [a, b, c] = [0, 1, 2].map(|i| mesh.vertices[triangle[i] as usize]);
                let edge = |to: Vertex| -> Vec3 {
                    std::array::from_fn(|i| to.position[i] - a.position[i])
                };
                let (u, v) = (edge(b), edge(c));
                let face = [
                    u[1] * v[2] - u[2] * v[1],
                    u[2] * v[0] - u[0] * v[2],
                    u[0] * v[1] - u[1] * v[0],
                ];
                for vertex in [a, b, c] {
                    let normal = vertex.normal;
                    let length = normal.iter().map(|part| part * part).sum::<f32>();
                    assert!((length - 1.0).abs() < 1e-5);
                    let facing: f32 = face.iter().zip(normal).map(|(f, n)| f * n).sum();
                    assert!(facing > 0.0, "{triangle:?} faces away from its normal");
                }
            }
        }
    }

    #[test]
    fn pedestal_meshes_match_the_picked_cylinder() {
        for id in PedestalId::all() {
            let [x, height, z] = id.top_centre();
            for vertex in pedestal(id).vertices {
                let [vx, vy, vz] = vertex.position;
                assert!(((vx - x).hypot(vz - z) - PEDESTAL_RADIUS).abs() < 1e-5);
                assert!(vy == 0.0 || vy == height);
                assert!(vx.hypot(vz) < CHAMBER_RADIUS);
            }
        }
    }

    #[test]
    fn meshes_have_the_expected_size() {
        // A fan of n - 2 triangles for the disc, and two per side.
        let sizes = |mesh: Mesh| (mesh.vertices.len(), mesh.indices.len());
        assert_eq!(sizes(chamber()), (48 * 5, (46 + 96) * 3));
        assert_eq!(
            sizes(pedestal(PedestalId::new(0).unwrap())),
            (24 * 5, (22 + 48) * 3)
        );
    }

    #[test]
    fn bytes_are_little_endian_position_then_normal() {
        let mesh = Mesh {
            vertices: vec![Vertex {
                position: [1.0, -2.0, 0.5],
                normal: [0.0, 1.0, 0.0],
            }],
            indices: vec![0, 258],
        };
        assert_eq!(
            mesh.vertex_bytes(),
            [
                0, 0, 0x80, 0x3f, 0, 0, 0, 0xc0, 0, 0, 0, 0x3f, // position
                0, 0, 0, 0, 0, 0, 0x80, 0x3f, 0, 0, 0, 0, // normal
            ]
        );
        assert_eq!(mesh.index_bytes(), [0, 0, 0, 0, 2, 1, 0, 0]);

        let chamber = chamber();
        assert_eq!(
            chamber.vertex_bytes().len(),
            chamber.vertices.len() * Vertex::SIZE
        );
    }
}
