// Copies the finished chamber image into the window.

@group(0) @binding(0) var image: texture_2d<f32>;
@group(0) @binding(1) var image_sampler: sampler;

struct VertexOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

// One triangle that covers the viewport.
@vertex
fn vs_blit(@builtin(vertex_index) index: u32) -> VertexOut {
    let corner = vec2<f32>(f32((index << 1u) & 2u), f32(index & 2u));
    var out: VertexOut;
    out.clip = vec4<f32>(corner.x * 2.0 - 1.0, 1.0 - corner.y * 2.0, 0.0, 1.0);
    out.uv = corner;
    return out;
}

// For targets that encode sRGB themselves.
@fragment
fn fs_linear(in: VertexOut) -> @location(0) vec4<f32> {
    return textureSample(image, image_sampler, in.uv);
}

// For targets that store what is written.
@fragment
fn fs_encode(in: VertexOut) -> @location(0) vec4<f32> {
    let color = textureSample(image, image_sampler, in.uv);
    let low = color.rgb * 12.92;
    let high = 1.055 * pow(max(color.rgb, vec3<f32>(0.0)), vec3<f32>(1.0 / 2.4)) - 0.055;
    return vec4<f32>(select(high, low, color.rgb <= vec3<f32>(0.0031308)), color.a);
}
