struct Camera { columns: array<vec4<f32>, 4>, color: vec4<f32> }
@group(0) @binding(0) var<uniform> camera: Camera;
@group(0) @binding(1) var<storage, read> joints: array<vec4<f32>>;
struct Out { @builtin(position) position: vec4<f32>, @location(0) color: vec4<f32> }
fn joint_position(index: u32, position: vec3<f32>) -> vec4<f32> {
    let offset = index * 4u;
    return joints[offset] * position.x + joints[offset + 1u] * position.y
        + joints[offset + 2u] * position.z + joints[offset + 3u];
}
@vertex fn vs_main(@location(0) position: vec3<f32>, @location(1) indices: vec4<u32>, @location(2) weights: vec4<f32>) -> Out {
    let world = joint_position(indices.x, position) * weights.x
        + joint_position(indices.y, position) * weights.y
        + joint_position(indices.z, position) * weights.z
        + joint_position(indices.w, position) * weights.w;
    var out: Out;
    out.position = camera.columns[0] * world.x + camera.columns[1] * world.y
        + camera.columns[2] * world.z + camera.columns[3] * world.w;
    out.color = camera.color;
    return out;
}
@fragment fn fs_main(in: Out) -> @location(0) vec4<f32> { return in.color; }
