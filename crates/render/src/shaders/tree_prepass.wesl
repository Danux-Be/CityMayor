// Arbres, pré-passe (profondeur et normales) et ombres : mêmes trous que la
// passe principale (`tree.wesl`) — détourage de l'atlas, fondu entre niveaux
// de détail par tramage, feuilles tombées l'hiver. Les normales servent à
// l'occlusion ambiante (SSAO) : sans elles, elle lisait celles du décor
// caché derrière le feuillage, et poteaux, voitures et bords de route s'y
// dessinaient en sombre.

import bevy_pbr::{
    prepass::io::{VertexOutput, FragmentOutput},
    render::{pbr_bindings, mesh_view_bindings::view},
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

fn cut_out(in: VertexOutput) {
    @if(VISIBILITY_RANGE_DITHER)
    visibility_range_dither(in.position, in.visibility_range_dither);

    @if(VERTEX_UVS_A) {
    let color = pbr_bindings::material.base_color * textureSampleBias(pbr_bindings::base_color_texture, pbr_bindings::base_color_sampler, in.uv, view.mip_bias);
    var alpha = color.a;
    let cell = vec2<i32>(floor(in.uv * 4.0));
    let deciduous = (cell.y == 0 && (cell.x == 1 || cell.x == 2)) || (cell.y >= 2 && cell.x >= 2);
    if (deciduous) {
        // Même calcul que `tree.wesl` : la moitié des feuilles tombe l'hiver.
        let leaf = smoothstep(1.15, 1.5, color.g / max(color.b, 0.001)) * step(color.r, color.g * 1.15);
        let gone = step(hash(floor(in.world_position.xyz * 2.5)), params.season.w * 0.55) * leaf;
        alpha = alpha * (1.0 - gone);
    }
    if (alpha < pbr_bindings::material.alpha_cutoff) {
        discard;
    }
    }
}

@if(PREPASS_FRAGMENT)
@fragment
fn fragment(in: VertexOutput) -> FragmentOutput {
    cut_out(in);
    var out: FragmentOutput;
    @if(NORMAL_PREPASS)
    out.normal = vec4(normalize(in.world_normal) * 0.5 + vec3(0.5), 1.0);
    @if(MOTION_VECTOR_PREPASS)
    out.motion_vector = vec2(0.0);
    @if(UNCLIPPED_DEPTH_ORTHO_EMULATION)
    out.frag_depth = in.unclipped_depth;
    return out;
}

@if(!PREPASS_FRAGMENT)
@fragment
fn fragment(in: VertexOutput) {
    cut_out(in);
}
