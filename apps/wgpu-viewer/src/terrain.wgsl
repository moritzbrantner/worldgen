struct Frame {
    view_proj: mat4x4<f32>,
    camera: vec4<f32>,
    sun: vec4<f32>,
    sky: vec4<f32>,
};

@group(0) @binding(0) var<uniform> frame: Frame;

// Compact vertices (#76): quantum steps from the chunk origin, an octahedral
// normal and an sRGB-encoded colour; the origin and quantum are per chunk.
struct VertexIn {
    @location(0) steps: vec4<u32>,
    @location(1) octahedral: vec2<f32>,
    @location(2) srgb: vec4<f32>,
    @location(3) origin: vec4<f32>,
};

fn decode_octahedral(e: vec2<f32>) -> vec3<f32> {
    var n = vec3<f32>(e.x, 1.0 - abs(e.x) - abs(e.y), e.y);
    let t = max(-n.y, 0.0);
    n.x -= select(-t, t, n.x >= 0.0);
    n.z -= select(-t, t, n.z >= 0.0);
    return normalize(n);
}

fn linear_from_srgb(c: vec3<f32>) -> vec3<f32> {
    return select(pow((c + 0.055) / 1.055, vec3<f32>(2.4)), c / 12.92, c <= vec3<f32>(0.04045));
}

struct VertexOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec3<f32>,
};

@vertex
fn vs_main(input: VertexIn) -> VertexOut {
    var out: VertexOut;
    let position = input.origin.xyz + vec3<f32>(input.steps.xyz) * input.origin.w;
    out.clip = frame.view_proj * vec4<f32>(position, 1.0);
    out.world = position;
    out.normal = decode_octahedral(input.octahedral);
    out.color = linear_from_srgb(input.srgb.rgb);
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
