struct Frame {
    view_proj: mat4x4<f32>,
    camera: vec4<f32>,
    sun: vec4<f32>,
    sky: vec4<f32>,
};

@group(0) @binding(0) var<uniform> frame: Frame;

struct VertexIn {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec3<f32>,
};

struct VertexOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec3<f32>,
};

@vertex
fn vs_main(input: VertexIn) -> VertexOut {
    var out: VertexOut;
    out.clip = frame.view_proj * vec4<f32>(input.position, 1.0);
    out.world = input.position;
    out.normal = input.normal;
    out.color = input.color;
    return out;
}

@fragment
fn fs_main(input: VertexOut) -> @location(0) vec4<f32> {
    let normal = normalize(input.normal);
    let diffuse = max(dot(normal, normalize(frame.sun.xyz)), 0.0);
    let ambient = mix(0.35, 0.55, normal.y * 0.5 + 0.5);
    let lit = input.color * (ambient + diffuse * 0.75);
    let distance = length(input.world - frame.camera.xyz);
    let fog = clamp((distance - frame.sky.w * 0.55) / (frame.sky.w * 0.45), 0.0, 1.0);
    return vec4<f32>(mix(lit, frame.sky.xyz, fog), 1.0);
}
