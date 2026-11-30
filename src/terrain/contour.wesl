import bevy_pbr::render::forward_io::{VertexOutput, FragmentOutput};
import bevy_pbr::render::pbr_fragment::pbr_input_from_standard_material;
import bevy_pbr::render::pbr_functions::{alpha_discard, apply_pbr_lighting, main_pass_post_lighting_processing};

// x: 等深線の間隔(m)  y: 線の太さ(px)  z: 太線にする間隔(本数)  w: 未使用
@group(constants::MATERIAL_BIND_GROUP) @binding(100) var<uniform> contour_params: vec4<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(101) var<uniform> contour_color: vec4<f32>;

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
    let minor = line_mask(depth_m / contour_params.x, contour_params.y);
    let major = line_mask(depth_m / (contour_params.x * contour_params.z), contour_params.y * 2.0);
    let line = max(minor * 0.6, major);

    // 光の当たり方に左右されず見えるよう、発光として足す。
    pbr_input.material.emissive = vec4<f32>(
        pbr_input.material.emissive.rgb + contour_color.rgb * line,
        pbr_input.material.emissive.a,
    );

    var out: FragmentOutput;
    out.color = apply_pbr_lighting(pbr_input);
    out.color = main_pass_post_lighting_processing(pbr_input, out.color);
    return out;
}
