import bevy_pbr::render::forward_io::{VertexOutput, FragmentOutput};
import bevy_pbr::render::pbr_fragment::pbr_input_from_standard_material;
import bevy_pbr::render::pbr_functions::{alpha_discard, apply_pbr_lighting, main_pass_post_lighting_processing};

// x: 等深線の間隔(m)  y: 線の太さ(px)  z: 太線にする間隔(本数)  w: 未使用
@group(constants::MATERIAL_BIND_GROUP) @binding(100) var<uniform> contour_params: vec4<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(101) var<uniform> contour_color: vec4<f32>;

// x: コースティクスの強さ(見る位置の深度で決まる 0〜1)  y: 時刻(秒)  z: 地肌の雑音の重ね数(品質で変える)
@group(constants::MATERIAL_BIND_GROUP) @binding(102) var<uniform> caustic_params: vec4<f32>;

// 海面を透かした光の網目(0〜1)。波の向きを重ねて、明るい線と暗い面を作る。
fn caustic_pattern(p: vec2<f32>, t: f32) -> f32 {
    let tau = 6.2831853;
    var sum = 0.0;
    sum += sin(tau * (p.x) + t * 0.9);
    sum += sin(tau * (p.y) + t * 1.1 + 1.7);
    sum += sin(tau * (p.x + p.y) + t * 0.7 + 3.1);
    sum += sin(tau * (p.x - p.y) + t * 1.3 + 4.4);
    sum += sin(tau * (2.0 * p.x + p.y) + t * 0.8 + 0.9);
    sum += sin(tau * (p.x + 2.0 * p.y) + t * 1.0 + 5.3);
    let n = sum / 6.0;
    return pow(1.0 - abs(n), 7.0);
}

fn hash21(p: vec2<f32>) -> f32 {
    var q = fract(p * vec2<f32>(0.1031, 0.1030));
    q += dot(q, q.yx + 33.33);
    return fract((q.x + q.y) * q.x);
}

fn value_noise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let s = f * f * (3.0 - 2.0 * f);
    let a = hash21(i);
    let b = hash21(i + vec2<f32>(1.0, 0.0));
    let c = hash21(i + vec2<f32>(0.0, 1.0));
    let d = hash21(i + vec2<f32>(1.0, 1.0));
    return mix(mix(a, b, s.x), mix(c, d, s.x), s.y);
}

// 重ねる数は品質で変える(caustic_params.z)。
fn fbm(p0: vec2<f32>, octaves: i32) -> f32 {
    var p = p0;
    var sum = 0.0;
    var amp = 0.5;
    var norm = 0.0;
    for (var o = 0; o < octaves; o++) {
        sum += amp * value_noise(p);
        norm += amp;
        amp *= 0.5;
        p = p * 2.03 + vec2<f32>(17.1, 9.2);
    }
    return sum / norm;
}

// 値 v が整数に近いほど 1 になる、画面上で一定の太さの線。
fn line_mask(v: f32, width_px: f32) -> f32 {
    let distance_to_line = abs(fract(v - 0.5) - 0.5);
    let pixel_size = max(fwidth(v), 1e-5);
    return 1.0 - clamp(distance_to_line / (pixel_size * width_px), 0.0, 1.0);
}

@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
    var pbr_input = pbr_input_from_standard_material(in, is_front);
    pbr_input.material.base_color = alpha_discard(
        pbr_input.material.flags,
        pbr_input.material.alpha_cutoff,
        pbr_input.material.base_color,
    );

    let depth_m = -in.world_position.y;

    // 砂・泥・岩の混ざり。傾き・深さ・雑音で決める。
    let octaves = i32(max(caustic_params.z, 1.0));
    let ground = in.world_position.xz;
    let large = fbm(ground * 0.004, octaves);
    let mid = fbm(ground * 0.03, octaves);
    let fine = fbm(ground * 0.5, octaves);
    let slope = 1.0 - clamp(in.world_normal.y, 0.0, 1.0);
    let rock_w = smoothstep(0.1, 0.28, slope + (mid - 0.5) * 0.14);
    let deep_mud = smoothstep(250.0, 900.0, depth_m) * 0.35;
    let mud_w = smoothstep(0.42, 0.68, large + deep_mud) * (1.0 - rock_w);
    let sand = vec3<f32>(0.36, 0.31, 0.21);
    let mud = vec3<f32>(0.15, 0.14, 0.12);
    let rock = vec3<f32>(0.27, 0.26, 0.25) * (0.85 + 0.3 * sin(in.world_position.y * 0.35 + mid * 6.0));
    var ground_color = mix(sand, mud, mud_w);
    ground_color = mix(ground_color, rock, rock_w);
    ground_color = ground_color * (0.78 + 0.44 * fine);
    pbr_input.material.base_color = vec4<f32>(ground_color, pbr_input.material.base_color.a);
    pbr_input.material.perceptual_roughness = mix(mix(0.85, 0.96, mud_w), 0.7, rock_w);
    // 細かい凹凸(砂の波紋・岩の肌)。法線を少し揺らす。
    let e = 0.35;
    let gx = fbm((ground + vec2<f32>(e, 0.0)) * 0.5, octaves) - fine;
    let gz = fbm((ground + vec2<f32>(0.0, e)) * 0.5, octaves) - fine;
    let bump = mix(1.6, 3.2, rock_w);
    pbr_input.N = normalize(pbr_input.N + vec3<f32>(-gx, 0.0, -gz) * bump);

    let minor = line_mask(depth_m / contour_params.x, contour_params.y);
    let major = line_mask(depth_m / (contour_params.x * contour_params.z), contour_params.y * 2.0);
    let line = max(minor * 0.3, major * 0.7);

    // 光の当たり方に左右されず見えるよう、発光として足す。
    pbr_input.material.emissive = vec4<f32>(
        pbr_input.material.emissive.rgb + contour_color.rgb * line,
        pbr_input.material.emissive.a,
    );

    // 海底の地肌。深海では日光がほとんど届かず真っ黒になり、水と見分けがつかないので、
    // 斜面ほど暗い弱い自己発光を足す。霧は後段でかかるので、遠くは水の色に溶ける。
    let slope_shade = 0.3 + 0.7 * pow(clamp(in.world_normal.y, 0.0, 1.0), 24.0);
    pbr_input.material.emissive = vec4<f32>(
        pbr_input.material.emissive.rgb + vec3<f32>(0.85, 0.95, 0.9) * contour_params.w * slope_shade,
        pbr_input.material.emissive.a,
    );

    // コースティクス: 面が 80 m 以浅のとき、浅いほど強い。上を向いた面ほど強く受ける。
    let surface_fade = 1.0 - smoothstep(20.0, 80.0, depth_m);
    let facing_up = clamp(in.world_normal.y, 0.0, 1.0);
    let caustic = caustic_pattern(in.world_position.xz / 35.0, caustic_params.y) * caustic_params.x * surface_fade * facing_up;
    pbr_input.material.emissive = vec4<f32>(
        pbr_input.material.emissive.rgb + vec3<f32>(0.35, 0.8, 1.0) * caustic * 1.6,
        pbr_input.material.emissive.a,
    );

    var out: FragmentOutput;
    out.color = apply_pbr_lighting(pbr_input);
    out.color = main_pass_post_lighting_processing(pbr_input, out.color);
    return out;
}
