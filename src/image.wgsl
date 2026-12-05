struct Uniforms {
    first_size: vec2f,
    second_size: vec2f,
    viewport_size: vec2f,
    pan: vec2f,
    scale: f32,
    second_scale: f32,
    interpolation: u32,
    mode: u32,
    divider: f32,
    opacity: f32,
    padding0: f32,
    padding1: f32,
};

@group(0) @binding(0) var<uniform> uniforms: Uniforms;
@group(0) @binding(1) var first_texture: texture_2d<f32>;
@group(0) @binding(2) var second_texture: texture_2d<f32>;
@group(0) @binding(3) var nearest_sampler: sampler;
@group(0) @binding(4) var linear_sampler: sampler;

struct VertexOutput {
    @builtin(position) position: vec4f,
    @location(0) uv: vec2f,
};

@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> VertexOutput {
    var positions = array<vec2f, 3>(
        vec2f(-1.0, -1.0),
        vec2f(3.0, -1.0),
        vec2f(-1.0, 3.0),
    );
    let position = positions[index];
    var output: VertexOutput;
    output.position = vec4f(position, 0.0, 1.0);
    output.uv = vec2f((position.x + 1.0) * 0.5, (1.0 - position.y) * 0.5);
    return output;
}

fn image_uv(screen_uv: vec2f, image_size: vec2f, scale: f32) -> vec2f {
    let point = screen_uv * uniforms.viewport_size;
    let pixel = (point - uniforms.viewport_size * 0.5 - uniforms.pan) / scale;
    return (pixel + image_size * 0.5) / image_size;
}

fn bicubic_weight(value: f32) -> vec4f {
    let squared = value * value;
    let cubed = squared * value;
    return vec4f(
        -0.5 * cubed + squared - 0.5 * value,
        1.5 * cubed - 2.5 * squared + 1.0,
        -1.5 * cubed + 2.0 * squared + 0.5 * value,
        0.5 * cubed - 0.5 * squared,
    );
}

fn bicubic_sample(texture: texture_2d<f32>, uv: vec2f, size: vec2f) -> vec4f {
    if uv.x < 0.0 || uv.x > 1.0 || uv.y < 0.0 || uv.y > 1.0 {
        return vec4f(0.0);
    }

    let coordinate = uv * size - vec2f(0.5);
    let base = floor(coordinate);
    let fraction = coordinate - base;
    let wx = bicubic_weight(fraction.x);
    let wy = bicubic_weight(fraction.y);
    var color = vec4f(0.0);

    for (var y = 0; y < 4; y += 1) {
        for (var x = 0; x < 4; x += 1) {
            let offset = vec2f(f32(x), f32(y));
            let sample_uv = (base + offset + vec2f(0.5)) / size;
            color += textureSampleLevel(texture, nearest_sampler, sample_uv, 0.0) * wx[x] * wy[y];
        }
    }
    return vec4f(max(color.rgb, vec3f(0.0)), clamp(color.a, 0.0, 1.0));
}

fn sample_image(texture: texture_2d<f32>, uv: vec2f, size: vec2f) -> vec4f {
    if uv.x < 0.0 || uv.x > 1.0 || uv.y < 0.0 || uv.y > 1.0 {
        return vec4f(0.0);
    }
    if uniforms.interpolation == 0u {
        return textureSampleLevel(texture, nearest_sampler, uv, 0.0);
    }
    if uniforms.interpolation == 1u {
        return textureSampleLevel(texture, linear_sampler, uv, 0.0);
    }
    return bicubic_sample(texture, uv, size);
}

fn over(bottom: vec4f, top: vec4f, opacity: f32) -> vec4f {
    let top_alpha = top.a * opacity;
    let alpha = top_alpha + bottom.a * (1.0 - top_alpha);
    if alpha <= 0.00001 {
        return vec4f(0.0);
    }
    let rgb = (top.rgb * top_alpha + bottom.rgb * bottom.a * (1.0 - top_alpha)) / alpha;
    return vec4f(rgb, alpha);
}

@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4f {
    let first_uv = image_uv(input.uv, uniforms.first_size, uniforms.scale);
    let second_uv = image_uv(input.uv, uniforms.second_size, uniforms.second_scale);
    let first = sample_image(first_texture, first_uv, uniforms.first_size);

    if uniforms.mode == 0u {
        return first;
    }

    let second = sample_image(second_texture, second_uv, uniforms.second_size);
    if uniforms.mode == 1u {
        if input.uv.x < uniforms.divider {
            return first;
        }
        return second;
    }
    return over(first, second, uniforms.opacity);
}
