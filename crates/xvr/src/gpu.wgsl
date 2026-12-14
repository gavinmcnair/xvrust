// The interface is drawn by the CPU into `overlay`; where it left a hole
// (alpha set) the picture is scaled here.

struct View {
    // Where the whole picture would lie, in window pixels: x, y, w, h.
    dest: vec4<f32>,
    image: vec2<f32>,
    nearest: f32,
    pad: f32,
}

@group(0) @binding(0) var<uniform> view: View;
@group(0) @binding(1) var overlay: texture_2d<f32>;
@group(0) @binding(2) var picture: texture_2d<f32>;
@group(0) @binding(3) var smooth_sampler: sampler;

@vertex
fn vertex(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    // One triangle that covers the window.
    let corner = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4<f32>(corner * 2.0 - 1.0, 0.0, 1.0);
}

@fragment
fn fragment(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let top = textureLoad(overlay, vec2<i32>(position.xy), 0);
    if top.a < 0.5 {
        return vec4<f32>(top.rgb, 1.0);
    }
    // Picture pixels per window pixel.
    let scale = view.image / view.dest.zw;
    let at = (position.xy - view.dest.xy) * scale;
    if view.nearest > 0.5 {
        let texel = clamp(vec2<i32>(floor(at)), vec2<i32>(0), vec2<i32>(view.image) - 1);
        return vec4<f32>(textureLoad(picture, texel, 0).rgb, 1.0);
    }
    // Shrinking: average enough samples to cover the area of one window pixel.
    let count = vec2<i32>(clamp(ceil(scale - 0.01), vec2<f32>(1.0), vec2<f32>(8.0)));
    var sum = vec3<f32>(0.0);
    for (var j = 0; j < count.y; j++) {
        for (var i = 0; i < count.x; i++) {
            let offset = (vec2<f32>(f32(i), f32(j)) + 0.5) / vec2<f32>(count) - 0.5;
            let uv = (at + offset * scale) / view.image;
            sum += textureSampleLevel(picture, smooth_sampler, uv, 0.0).rgb;
        }
    }
    return vec4<f32>(sum / f32(count.x * count.y), 1.0);
}
