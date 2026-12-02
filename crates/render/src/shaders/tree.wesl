// Arbres : matériau standard (atlas détouré), teinté selon la saison.
//
// L'atlas est une grille de 4 × 4 cellules : feuillages en haut (épicéa,
// chêne, bouleau, pin), écorces dessous, imposteurs sur les deux dernières
// rangées (épicéa, pin, chêne, bouleau).

import bevy_pbr::render::{
    pbr_fragment::pbr_input_from_standard_material,
    forward_io::{VertexOutput, FragmentOutput},
    pbr_functions::{alpha_discard, apply_pbr_lighting, main_pass_post_lighting_processing},
};

@if(VISIBILITY_RANGE_DITHER)
import bevy_pbr::render::pbr_functions::visibility_range_dither;

struct TreeParams {
    // x, y : neige à 0 m et 300 m ; z : automne ; w : hiver.
    season: vec4<f32>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(100) var<uniform> params: TreeParams;

fn hash(p: vec3<f32>) -> f32 {
    return fract(sin(dot(p, vec3<f32>(127.1, 311.7, 74.7))) * 43758.5453);
}

@fragment
fn fragment(
    in: VertexOutput,
    @builtin(front_facing) is_front: bool,
) -> FragmentOutput {
    @if(VISIBILITY_RANGE_DITHER)
    visibility_range_dither(in.position, in.visibility_range_dither);

    var pbr_input = pbr_input_from_standard_material(in, is_front);
    var color = pbr_input.material.base_color;
    let cell = vec2<i32>(floor(in.uv * 4.0));
    let deciduous = (cell.y == 0 && (cell.x == 1 || cell.x == 2)) || (cell.y >= 2 && cell.x >= 2);
    // Feuille plutôt que tronc : plus de vert que de bleu.
    let leaf = smoothstep(1.15, 1.5, color.g / max(color.b, 0.001)) * step(color.r, color.g * 1.15);
    if (deciduous) {
        let grey = dot(color.rgb, vec3<f32>(0.299, 0.587, 0.114));
        // Chaque bouquet a sa couleur : jaune, orange, rouille.
        let patch_id = hash(floor(in.world_position.xyz / 9.0));
        let rust = mix(vec3<f32>(2.1, 1.35, 0.25), vec3<f32>(2.0, 0.8, 0.22), patch_id);
        let fallen = mix(vec3<f32>(1.25, 1.0, 0.8), vec3<f32>(1.05, 0.95, 0.85), patch_id);
        var tinted = mix(color.rgb, grey * rust, leaf * params.season.z * 0.85);
        tinted = mix(tinted, grey * fallen, leaf * params.season.w);
        // L'hiver, la moitié des feuilles est tombée.
        let gone = step(hash(floor(in.world_position.xyz * 2.5)), params.season.w * 0.55) * leaf;
        color = vec4<f32>(tinted, color.a * (1.0 - gone));
    }
    let cover = mix(params.season.x, params.season.y, clamp(in.world_position.y / 300.0, 0.0, 1.0));
    // Les imposteurs et cartes ont une normale de canopée : neige sur le haut.
    // Les branches nues en gardent peu.
    let top = smoothstep(0.1, 0.75, in.world_normal.y) * select(0.75, 0.75 - params.season.w * 0.5, deciduous);
    // Imposteur : sa normale regarde le ciel partout, il blanchirait en entier.
    let share = select(1.0, 0.45, cell.y >= 2);
    color = vec4<f32>(mix(color.rgb, vec3<f32>(0.78, 0.81, 0.86), cover * top * share), color.a);
    pbr_input.material.base_color = alpha_discard(pbr_input.material.flags, pbr_input.material.alpha_cutoff, color);

    var out: FragmentOutput;
    out.color = apply_pbr_lighting(pbr_input);
    out.color = main_pass_post_lighting_processing(pbr_input, out.color);
    return out;
}
