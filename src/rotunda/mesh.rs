//! Procedural geometry for the Rotunda chamber, and its packing into vertex and index bytes.
//!
//! Triangles are counter-clockwise when seen from the side their normals face. How the
//! chamber looks is presentation only: nothing here affects a layout or its encoding.

use std::f32::consts::{PI, TAU};

use super::camera::{Vec3, PEDESTAL_RADIUS};

/// Radius of the back of an alcove, and of the wall around its opening. The wall stands
/// further out than anything a pointer can pick, so it never hides a pedestal.
const CHAMBER_RADIUS: f32 = 7.5;
const WALL_RADIUS: f32 = 7.05;
const CHAMBER_HEIGHT: f32 = 4.5;
const CHAMBER_SEGMENTS: u16 = 48;
const PEDESTAL_SEGMENTS: u16 = 32;
/// Half of one alcove's share of the circle, and half of its opening, in degrees.
const ALCOVE_HALF_DEGREES: f32 = 15.0;
const OPENING_HALF_DEGREES: f32 = 12.0;
/// The opening is an arch: straight sides up to `SPRING_HEIGHT`, then a half ellipse.
const SPRING_HEIGHT: f32 = 2.6;
const ARCH_RISE: f32 = 1.1;
const ARCH_SEGMENTS: u16 = 12;
/// The back of an alcove is narrower and lower than its opening, so the sides show.
const BACK_WIDTH: f32 = 0.86;
const BACK_HEIGHT: f32 = 0.93;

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

/// A level disc facing up, or down when `facing_up` is false.
fn disc(mesh: &mut Mesh, height: f32, radius: f32, segments: u16, facing_up: bool) {
    let mut rim: Vec<Vertex> = circle(segments)
        .iter()
        .take(usize::from(segments))
        .map(|side| Vertex {
            position: [radius * side[0], height, radius * side[2]],
            normal: [0.0, if facing_up { 1.0 } else { -1.0 }, 0.0],
        })
        .collect();
    if !facing_up {
        rim.reverse();
    }
    mesh.polygon(&rim);
}

/// The floor and the ceiling.
pub fn room() -> Mesh {
    let mut mesh = Mesh::default();
    disc(&mut mesh, 0.0, CHAMBER_RADIUS, CHAMBER_SEGMENTS, true);
    disc(
        &mut mesh,
        CHAMBER_HEIGHT,
        CHAMBER_RADIUS,
        CHAMBER_SEGMENTS,
        false,
    );
    mesh
}

/// A flat four-sided face, given counter-clockwise.
fn quad(mesh: &mut Mesh, corners: [Vec3; 4]) {
    let edge = |to: Vec3| -> Vec3 { std::array::from_fn(|i| to[i] - corners[0][i]) };
    let (u, v) = (edge(corners[1]), edge(corners[2]));
    let face = [
        u[1] * v[2] - u[2] * v[1],
        u[2] * v[0] - u[0] * v[2],
        u[0] * v[1] - u[1] * v[0],
    ];
    let length = face.iter().map(|part| part * part).sum::<f32>().sqrt();
    let normal = face.map(|part| part / length);
    mesh.polygon(&corners.map(|position| Vertex { position, normal }));
}

/// The alcove at azimuth 0: the wall around its arched opening, and the niche behind it.
/// Turned copies of it close the whole circle.
pub fn alcove() -> Mesh {
    let at = |radius: f32, degrees: f32, y: f32| -> Vec3 {
        let (sin, cos) = degrees.to_radians().sin_cos();
        [radius * sin, y, radius * cos]
    };
    let arch: Vec<[f32; 2]> = (0..=ARCH_SEGMENTS)
        .map(|i| {
            let angle = f32::from(i) / f32::from(ARCH_SEGMENTS) * PI;
            [
                -OPENING_HALF_DEGREES * angle.cos(),
                SPRING_HEIGHT + ARCH_RISE * angle.sin().max(0.0),
            ]
        })
        .collect();
    let front = |[degrees, y]: [f32; 2]| at(WALL_RADIUS, degrees, y);
    let back = |[degrees, y]: [f32; 2]| at(CHAMBER_RADIUS, degrees * BACK_WIDTH, y * BACK_HEIGHT);
    let mut mesh = Mesh::default();

    let (outer, inner) = (ALCOVE_HALF_DEGREES, OPENING_HALF_DEGREES);
    for [from, to] in [[-outer, -inner], [inner, outer]] {
        quad(
            &mut mesh,
            [
                [to, 0.0],
                [from, 0.0],
                [from, CHAMBER_HEIGHT],
                [to, CHAMBER_HEIGHT],
            ]
            .map(front),
        );
    }
    for pair in arch.windows(2) {
        let [a, b] = [pair[0], pair[1]];
        let above = |[degrees, _]: [f32; 2]| front([degrees, CHAMBER_HEIGHT]);
        let below = |[degrees, _]: [f32; 2]| back([degrees, 0.0]);
        quad(&mut mesh, [front(b), front(a), above(a), above(b)]);
        quad(&mut mesh, [back(b), back(a), front(a), front(b)]);
        quad(&mut mesh, [below(b), below(a), back(a), back(b)]);
    }
    let foot = |[degrees, _]: [f32; 2]| [degrees, 0.0];
    let (left, right) = (arch[0], arch[arch.len() - 1]);
    quad(
        &mut mesh,
        [back(left), back(foot(left)), front(foot(left)), front(left)],
    );
    quad(
        &mut mesh,
        [
            front(right),
            front(foot(right)),
            back(foot(right)),
            back(right),
        ],
    );
    mesh
}

/// A pedestal of height 1 at the origin. Stretched to a pedestal's height and moved to its
/// place, it is the cylinder that `camera::pick` tests. It has no underside, because it
/// stands on the floor.
pub fn pedestal() -> Mesh {
    let mut mesh = Mesh::default();
    disc(&mut mesh, 1.0, PEDESTAL_RADIUS, PEDESTAL_SEGMENTS, true);
    for pair in circle(PEDESTAL_SEGMENTS).windows(2) {
        let corner = |side: Vec3, y: f32| Vertex {
            position: [PEDESTAL_RADIUS * side[0], y, PEDESTAL_RADIUS * side[2]],
            normal: side,
        };
        mesh.polygon(&[
            corner(pair[0], 0.0),
            corner(pair[1], 0.0),
            corner(pair[1], 1.0),
            corner(pair[0], 1.0),
        ]);
    }
    mesh
}

#[cfg(test)]
mod tests {
    use super::super::camera::HOLOGRAM_RADIUS;
    use super::super::model::PedestalId;
    use super::*;

    fn all_meshes() -> Vec<Mesh> {
        vec![room(), alcove(), pedestal()]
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
    fn the_pedestal_mesh_is_the_picked_cylinder_at_height_one() {
        for vertex in pedestal().vertices {
            let [x, y, z] = vertex.position;
            assert!((x.hypot(z) - PEDESTAL_RADIUS).abs() < 1e-5);
            assert!(y == 0.0 || y == 1.0);
        }
    }

    #[test]
    fn walls_face_the_eye_and_stand_behind_everything_that_can_be_picked() {
        let reach = PedestalId::all()
            .map(|id| {
                let [x, _, z] = id.top_centre();
                x.hypot(z) + PEDESTAL_RADIUS.max(HOLOGRAM_RADIUS)
            })
            .fold(0.0, f32::max);
        let alcove = alcove();
        for triangle in alcove.indices.chunks(3) {
            let corners = [0, 1, 2].map(|i| alcove.vertices[triangle[i] as usize]);
            let [x, y, z]: Vec3 =
                std::array::from_fn(|i| corners.iter().map(|v| v.position[i]).sum::<f32>() / 3.0);
            let [nx, ny, nz] = corners[0].normal;
            let towards_eye = -x * nx + (1.5 - y) * ny - z * nz;
            assert!(towards_eye > 0.0, "{corners:?} faces away from the eye");
            // The nearest point of an edge to the axis is no nearer than its middle.
            for (a, b) in [(0, 1), (1, 2), (2, 0)] {
                let middle = |i: usize| (corners[a].position[i] + corners[b].position[i]) / 2.0;
                assert!(middle(0).hypot(middle(2)) > reach);
            }
        }
    }

    #[test]
    fn meshes_have_the_expected_size() {
        let triangles = |mesh: Mesh| mesh.indices.len() / 3;
        assert_eq!(triangles(room()), 2 * 46);
        assert_eq!(triangles(alcove()), 2 * (2 + 3 * 12 + 2));
        assert_eq!(triangles(pedestal()), 30 + 2 * 32);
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

        let room = room();
        assert_eq!(
            room.vertex_bytes().len(),
            room.vertices.len() * Vertex::SIZE
        );
    }
}
