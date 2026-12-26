struct Vertex {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
}
@vertex fn vertex(@location(0) xyz: vec3<f32>, @location(1) uv: vec2<f32>, @location(2) color: vec4<f32>) -> Vertex {
    return Vertex(vec4<f32>(xyz, 1.0), uv, color);
}
@fragment fn color(v: Vertex) -> @location(0) vec4<f32> {
    return v.color;
}
@group(0) @binding(0) var image: texture_2d<f32>;
@group(0) @binding(1) var nearest: sampler;
@fragment fn textured(v: Vertex) -> @location(0) vec4<f32> {
    return textureSample(image, nearest, v.uv) * v.color;
}
