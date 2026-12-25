// The Rotunda chamber: solid geometry, and the objects above filled pedestals.

struct Frame {
    view_proj: mat4x4<f32>,
    eye: vec4<f32>,
    light_dir: vec4<f32>,
}

@group(0) @binding(0) var<uniform> frame: Frame;
@group(1) @binding(0) var icons: texture_2d_array<f32>;
@group(1) @binding(1) var icon_sampler: sampler;

const HOVER = 1u;
const FOCUS = 2u;
const ALCOVE = 4u;

struct Instance {
    @location(2) model_0: vec4<f32>,
    @location(3) model_1: vec4<f32>,
    @location(4) model_2: vec4<f32>,
    @location(5) model_3: vec4<f32>,
    @location(6) tint: vec4<f32>,
    // Icon layer, state flags, pedestal number, unused.
    @location(7) misc: vec4<u32>,
}

fn highlighted(color: vec3<f32>, flags: u32) -> vec3<f32> {
    if (flags & HOVER) != 0u {
        return mix(color, vec3<f32>(1.0, 0.62, 0.14), 0.55);
    }
    if (flags & FOCUS) != 0u {
        return mix(color, vec3<f32>(1.0, 0.62, 0.14), 0.3);
    }
    return color;
}

struct SolidOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) @interpolate(flat) tint: vec3<f32>,
    @location(3) @interpolate(flat) flags: u32,
}

@vertex
fn vs_solid(
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    instance: Instance,
) -> SolidOut {
    let model = mat4x4<f32>(
        instance.model_0,
        instance.model_1,
        instance.model_2,
        instance.model_3,
    );
    let world = model * vec4<f32>(position, 1.0);
    var out: SolidOut;
    out.clip = frame.view_proj * world;
    out.world = world.xyz;
    // Models only turn, move and stretch upwards, which keeps these normals upright or level.
    out.normal = (model * vec4<f32>(normal, 0.0)).xyz;
    out.tint = instance.tint.rgb;
    out.flags = instance.misc.y;
    return out;
}

@fragment
fn fs_solid(in: SolidOut) -> @location(0) vec4<f32> {
    let normal = normalize(in.normal);
    var color = in.tint;
    if (in.flags & ALCOVE) != 0u {
        let inside = smoothstep(7.08, 7.14, length(in.world.xz));
        color = mix(vec3<f32>(0.40, 0.37, 0.32), in.tint, inside);
    }
    let sky = 0.5 + 0.5 * normal.y;
    let sun = max(dot(normal, frame.light_dir.xyz), 0.0);
    let to_eye = normalize(frame.eye.xyz - in.world);
    let facing = max(dot(normal, to_eye), 0.0);
    let light = 0.22 + 0.25 * sky + 0.45 * sun + 0.25 * facing;
    return vec4<f32>(highlighted(color * light, in.flags), 1.0);
}

struct HologramOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) @interpolate(flat) layer: u32,
    @location(2) @interpolate(flat) flags: u32,
}

// A disc that faces the eye and has the same outline as the sphere a pointer picks.
@vertex
fn vs_hologram(@builtin(vertex_index) index: u32, instance: Instance) -> HologramOut {
    let corner = vec2<f32>(f32((0x32u >> index) & 1u), f32((0x2cu >> index) & 1u));
    let uv = corner * 2.0 - 1.0;
    let centre = instance.model_3.xyz;
    let sphere_radius = instance.model_0.x;
    let offset = frame.eye.xyz - centre;
    let distance = length(offset);
    let forward = offset / distance;
    let right = normalize(cross(vec3<f32>(0.0, 1.0, 0.0), forward));
    let up = cross(forward, right);
    let ratio = sphere_radius / distance;
    let radius = sphere_radius / sqrt(1.0 - ratio * ratio);
    let world = centre + (right * uv.x + up * uv.y) * radius;
    var out: HologramOut;
    out.clip = frame.view_proj * vec4<f32>(world, 1.0);
    out.uv = uv;
    out.layer = instance.misc.x;
    out.flags = instance.misc.y;
    return out;
}

@fragment
fn fs_hologram(in: HologramOut) -> @location(0) vec4<f32> {
    let distance = length(in.uv);
    let edge = fwidth(distance);
    let coverage = 1.0 - smoothstep(1.0 - edge, 1.0, distance);
    let rim = smoothstep(0.86, 0.94, distance);
    var color = mix(vec3<f32>(0.02, 0.10, 0.11), vec3<f32>(0.20, 0.75, 0.68), rim);
    // The icon fills the square inside the rim.
    let icon_uv = vec2<f32>(in.uv.x, -in.uv.y) / 1.24 + 0.5;
    let icon = textureSampleLevel(icons, icon_sampler, icon_uv, in.layer, 0.0);
    if all(icon_uv >= vec2<f32>(0.0)) && all(icon_uv <= vec2<f32>(1.0)) {
        color = icon.rgb + color * (1.0 - icon.a);
    }
    return vec4<f32>(highlighted(color, in.flags) * coverage, coverage);
}
