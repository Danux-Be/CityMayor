// Habitants : squelette posé dans le vertex shader d'après une texture d'os
// (`pedestrians::People::bones`), une couche de texture par modèle.
//
// - Couleur de sommet = quatre influences, `os + poids`.
// - Étiquette d'instance (`pedestrians::instance_tag`) : ligne de la texture
//   d'os (une par image de mouvement), fraction, modèle, teintes.
// - Masque : R = haut (reteintable), G = cheveux (reteintables),
//   B = opacité (mèches découpées).
// - Manteau : coque du haut du corps, coordonnées de texture décalées de
//   `pedestrians::COAT_UV` ; montrée si l'étiquette porte une couleur de
//   manteau, réduite à un point sinon.
//
// Sert aussi à la passe préalable (profondeur et normales de l'occlusion
// ambiante) et aux ombres.

import bevy_pbr::{
    render::{
        mesh_functions,
        view_transformations::position_world_to_clip,
    },
};

@if(PREPASS_PIPELINE)
import bevy_pbr::prepass::io::{Vertex, VertexOutput, FragmentOutput, decompress_vertex};
@if(!PREPASS_PIPELINE)
import bevy_pbr::render::{
    pbr_fragment::pbr_input_from_standard_material,
    forward_io::{Vertex, VertexOutput, FragmentOutput, decompress_vertex},
    pbr_functions::{apply_pbr_lighting, main_pass_post_lighting_processing},
};

struct PersonParams {
    // Par modèle : luminance moyenne du haut (x) et des cheveux (y).
    shade: array<vec4<f32>, 16>,
    tops: array<vec4<f32>, 16>,
    hairs: array<vec4<f32>, 8>,
    coats: array<vec4<f32>, 8>,
}

// Coque du manteau ?
fn is_coat(uv: vec2<f32>) -> bool {
    return uv.x > 4.0;
}

@group(constants::MATERIAL_BIND_GROUP) @binding(100) var layers: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(101) var layers_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(102) var<uniform> params: PersonParams;
@group(constants::MATERIAL_BIND_GROUP) @binding(103) var masks: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(104) var masks_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(105) var bones: texture_2d<f32>;

// Matrice 3 × 4 (en lignes) d'un sommet, pour une image du mouvement.
fn pose(influences: vec4<f32>, row: u32) -> mat3x4<f32> {
    var m = mat3x4<f32>();
    var total = 0.0;
    for (var i = 0; i < 4; i++) {
        let bone = u32(influences[i]);
        let weight = fract(influences[i]);
        if (weight > 0.0) {
            let x = i32(bone) * 3;
            let y = i32(row);
            m += weight * mat3x4<f32>(
                textureLoad(bones, vec2<i32>(x, y), 0),
                textureLoad(bones, vec2<i32>(x + 1, y), 0),
                textureLoad(bones, vec2<i32>(x + 2, y), 0),
            );
            total += weight;
        }
    }
    return m * (1.0 / max(total, 1e-4));
}

fn apply(m: mat3x4<f32>, v: vec4<f32>) -> vec3<f32> {
    return vec3<f32>(dot(m[0], v), dot(m[1], v), dot(m[2], v));
}

@vertex
fn vertex(vertex_in: Vertex) -> VertexOutput {
    var out: VertexOutput;
    let vertex = decompress_vertex(vertex_in, vertex_in.instance_index);
    let tag = mesh_functions::get_tag(vertex_in.instance_index);
    let row = tag & 2047u;
    let blend = f32((tag >> 11u) & 15u) / 16.0;
    let m = pose(vertex.color, row) * (1.0 - blend) + pose(vertex.color, row + 1u) * blend;
    let position = apply(m, vec4<f32>(vertex.position, 1.0));

    let world_from_local = mesh_functions::get_world_from_local(vertex_in.instance_index);
    out.world_position = mesh_functions::mesh_position_local_to_world(world_from_local, vec4<f32>(position, 1.0));
    out.position = position_world_to_clip(out.world_position.xyz);
    @if(UNCLIPPED_DEPTH_ORTHO_EMULATION) {
        out.unclipped_depth = out.position.z;
        out.position.z = min(out.position.z, 1.0);
    }
    out.uv = vertex.uv;
    // Opaque pour le test de transparence des ombres.
    out.color = vec4<f32>(1.0);
    @if(!PREPASS_PIPELINE || NORMAL_PREPASS_OR_DEFERRED_PREPASS) {
        let normal = normalize(apply(m, vec4<f32>(vertex.normal, 0.0)));
        out.world_normal = mesh_functions::mesh_normal_local_to_world(normal, vertex_in.instance_index);
    }
    @if(VERTEX_OUTPUT_INSTANCE_INDEX)
    out.instance_index = vertex_in.instance_index;
    @if(VISIBILITY_RANGE_DITHER)
    out.visibility_range_dither = mesh_functions::get_visibility_range_dither_level(
        vertex_in.instance_index, world_from_local[3]);
    // Sans manteau : la coque disparaît (triangles réduits à un point).
    if (is_coat(vertex.uv) && ((tag >> 26u) & 7u) == 0u) {
        out.position = vec4<f32>(0.0, 0.0, 2.0, 1.0);
    }
    return out;
}

// Mèche transparente ? Hors de la pièce (marge de l'atlas), G vaut 0 :
// jamais troué de loin.
fn is_hole(mask: vec3<f32>) -> bool {
    return mask.g > 0.35 && mask.b < 0.4;
}

@if(PREPASS_PIPELINE)
fn cut_out(in: VertexOutput) {
    if (is_coat(in.uv)) {
        return;
    }
    @if(VERTEX_OUTPUT_INSTANCE_INDEX) {
        let layer = i32((mesh_functions::get_tag(in.instance_index) >> 15u) & 15u);
        if (is_hole(textureSample(masks, masks_sampler, in.uv, layer).rgb)) {
            discard;
        }
    }
}

@if(PREPASS_PIPELINE && PREPASS_FRAGMENT)
@fragment
fn fragment(in: VertexOutput) -> FragmentOutput {
    cut_out(in);
    var out: FragmentOutput;
    @if(NORMAL_PREPASS)
    out.normal = vec4(normalize(in.world_normal) * 0.5 + vec3(0.5), 1.0);
    @if(UNCLIPPED_DEPTH_ORTHO_EMULATION)
    out.frag_depth = in.unclipped_depth;
    return out;
}

@if(PREPASS_PIPELINE && !PREPASS_FRAGMENT)
@fragment
fn fragment(in: VertexOutput) {
    cut_out(in);
}

@if(!PREPASS_PIPELINE)
fn to_linear(c: vec3<f32>) -> vec3<f32> {
    return pow(c, vec3<f32>(2.2));
}

// Teinte une zone en gardant ses plis et ses ombres.
@if(!PREPASS_PIPELINE)
fn retint(texel: vec3<f32>, tint: vec3<f32>, reference: f32) -> vec3<f32> {
    let light = dot(texel, vec3<f32>(0.2126, 0.7152, 0.0722)) / max(reference, 0.01);
    return to_linear(tint) * clamp(light, 0.25, 1.6);
}

@if(!PREPASS_PIPELINE)
@fragment
fn fragment(
    in: VertexOutput,
    @builtin(front_facing) is_front: bool,
) -> FragmentOutput {
    var pbr_input = pbr_input_from_standard_material(in, is_front);
    @if(VERTEX_OUTPUT_INSTANCE_INDEX)
    let tag = mesh_functions::get_tag(in.instance_index);
    @else
    let tag = 0u;

    let layer = i32((tag >> 15u) & 15u);
    let top = (tag >> 19u) & 15u;
    let hair = (tag >> 23u) & 7u;
    let texel = textureSample(layers, layers_sampler, in.uv, layer).rgb;
    let mask = textureSample(masks, masks_sampler, in.uv, layer).rgb;
    let coat = (tag >> 26u) & 7u;
    if (is_coat(in.uv)) {
        // Drap uni ; les plis viennent de l'éclairage.
        pbr_input.material.base_color = vec4<f32>(to_linear(params.coats[coat].rgb), 1.0);
        pbr_input.material.perceptual_roughness = 0.8;
        pbr_input.material.reflectance = vec3<f32>(0.3);
        var coat_out: FragmentOutput;
        coat_out.color = main_pass_post_lighting_processing(pbr_input, apply_pbr_lighting(pbr_input));
        return coat_out;
    }
    if (is_hole(mask)) {
        discard;
    }
    let shade = params.shade[layer];
    var albedo = texel;
    if (top > 0u) {
        albedo = mix(albedo, retint(texel, params.tops[top].rgb, shade.x), smoothstep(0.3, 0.7, mask.r));
    }
    if (hair > 0u) {
        albedo = mix(albedo, retint(texel, params.hairs[hair].rgb, shade.y), smoothstep(0.3, 0.7, mask.g));
    }
    pbr_input.material.base_color = vec4<f32>(albedo, 1.0);
    pbr_input.material.perceptual_roughness = mix(0.85, 0.6, mask.g);
    pbr_input.material.reflectance = vec3<f32>(0.3);

    var out: FragmentOutput;
    out.color = main_pass_post_lighting_processing(pbr_input, apply_pbr_lighting(pbr_input));
    return out;
}
