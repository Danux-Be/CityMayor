// Eau : un plan au niveau de la mer.
//
// - Vagues : la normale est animée par une somme d'ondes, estompées au loin
//   (sinon elles scintillent en sous-échantillonnage).
// - Épaisseur d'eau : la pré-passe de profondeur donne le fond ; l'eau est
//   claire et transparente au bord, sombre au large, avec de l'écume sur le
//   rivage.
// - Reflet : le ciel (mêmes couleurs que la coupole, selon l'heure) dans la
//   direction réfléchie, dosé par Fresnel, plus le scintillement du soleil.

import bevy_pbr::render::{
    pbr_fragment::pbr_input_from_standard_material,
    forward_io::{VertexOutput, FragmentOutput},
    pbr_functions::{apply_pbr_lighting, main_pass_post_lighting_processing},
    mesh_view_bindings::{globals, view},
    view_transformations::depth_ndc_to_view_z,
};
@if(DEPTH_PREPASS) import bevy_pbr::prepass::utils::prepass_depth;

struct WaterParams {
    // x : amplitude des vagues, y : vitesse, z : distance d'atténuation (m).
    waves: vec4<f32>,
    // Ciel à l'horizon (rgb) ; w : nuit.
    horizon: vec4<f32>,
    // Ciel au zénith (rgb) ; w : intensité du reflet du soleil.
    zenith: vec4<f32>,
    // Direction vers le soleil (xyz) ; w : échelle du reflet (exposition).
    sun: vec4<f32>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(100) var<uniform> params: WaterParams;

fn wave(p: vec2<f32>, dir: vec2<f32>, frequency: f32, speed: f32, t: f32) -> vec2<f32> {
    let d = normalize(dir);
    let phase = dot(d, p) * frequency + t * speed;
    // Dérivée de sin(phase) : pente de la surface dans la direction de l'onde.
    return d * cos(phase) * frequency;
}

/// Épaisseur d'eau sous ce pixel (m), le long de l'axe de vue.
fn water_depth(frag: vec4<f32>) -> f32 {
    @if(DEPTH_PREPASS) {
        let ground = depth_ndc_to_view_z(prepass_depth(frag, 0u));
        let surface = depth_ndc_to_view_z(frag.z);
        return max(surface - ground, 0.0);
    }
    @else {
        return 50.0;
    }
}

@fragment
fn fragment(
    in: VertexOutput,
    @builtin(front_facing) is_front: bool,
) -> FragmentOutput {
    var pbr_input = pbr_input_from_standard_material(in, is_front);

    let p = in.world_position.xz;
    let t = globals.time * params.waves.y;
    var slope = vec2<f32>(0.0);
    slope += wave(p, vec2<f32>(1.0, 0.3), 0.21, 1.3, t) * 0.50;
    slope += wave(p, vec2<f32>(-0.4, 1.0), 0.37, 1.7, t) * 0.30;
    slope += wave(p, vec2<f32>(0.8, -0.9), 0.73, 2.3, t) * 0.15;
    slope += wave(p, vec2<f32>(-1.0, -0.2), 1.31, 3.1, t) * 0.08;

    let to_eye = view.world_position.xyz - in.world_position.xyz;
    let distance = length(to_eye);
    let fade = 1.0 / (1.0 + distance / params.waves.z);
    slope *= params.waves.x * fade;

    let normal = normalize(vec3<f32>(-slope.x, 1.0, -slope.y));
    pbr_input.N = normal;
    pbr_input.world_normal = normal;

    // Couleur et transparence selon l'épaisseur d'eau.
    let depth = water_depth(in.position);
    let shallow = smoothstep(0.0, 7.0, depth);
    let body = mix(vec3<f32>(0.10, 0.30, 0.30), vec3<f32>(0.015, 0.07, 0.10), shallow);
    pbr_input.material.base_color = vec4<f32>(body, mix(0.35, 0.92, smoothstep(0.0, 3.0, depth)));

    var color = apply_pbr_lighting(pbr_input);

    // Reflet du ciel, dosé par Fresnel (Schlick, eau ≈ 2 % de face).
    let v = to_eye / max(distance, 1e-3);
    let n_dot_v = clamp(dot(normal, v), 0.0, 1.0);
    let fresnel = 0.02 + 0.98 * pow(1.0 - n_dot_v, 5.0);
    let r = reflect(-v, normal);
    let sky = mix(params.horizon.rgb, params.zenith.rgb, pow(clamp(r.y, 0.0, 1.0), 0.6));
    let sun = normalize(params.sun.xyz);
    // Scintillement : étroit, teinté par le ciel autour du soleil (doré au
    // couchant), moins fort quand le soleil est bas.
    let glint = pow(max(dot(r, sun), 0.0), 900.0) * params.zenith.w * smoothstep(0.0, 0.5, sun.y + 0.15);
    let glint_tint = mix(vec3<f32>(1.0, 0.75, 0.5), vec3<f32>(1.0), smoothstep(0.1, 0.6, sun.y));
    color = vec4<f32>(mix(color.rgb, sky * params.sun.w, fresnel * 0.6) + glint_tint * glint, color.a);

    // Écume sur le rivage : une frange qui ondule avec le temps.
    let foam_line = smoothstep(0.7, 0.0, depth) * (0.55 + 0.45 * sin(depth * 9.0 - globals.time * 1.7 + p.x * 0.07));
    let lit = params.horizon.w;
    color = vec4<f32>(mix(color.rgb, vec3<f32>(0.85, 0.88, 0.88) * mix(1.0, 0.15, lit) * params.sun.w, clamp(foam_line, 0.0, 1.0) * 0.6), max(color.a, foam_line * 0.8));

    var out: FragmentOutput;
    out.color = main_pass_post_lighting_processing(pbr_input, color);
    return out;
}
