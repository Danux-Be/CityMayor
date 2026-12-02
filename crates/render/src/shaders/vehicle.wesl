// Véhicules : une texture-tableau de couleur et une de masque (une couche par
// modèle, `vehicles::VEHICLE_NAMES`), rendues par `tools/blender/make_vehicles.py`.
//
// - Couleur de sommet = moyeu (xyz) de la roue du sommet, w = 0 carrosserie,
//   1 roue arrière, 2 roue avant (directrice).
// - Étiquette d'instance (`vehicles::instance_tag`) : teinte, modèle, angle
//   des roues, braquage, freinage.
// - Masque : R = peinture (teintée), G = rugosité, B = vitre (0,5) / optique (1).

import bevy_pbr::render::{
    mesh_functions,
    view_transformations::position_world_to_clip,
};

// Passe préalable (profondeur et normales de l'occlusion ambiante) : seule
// la pose des roues y compte.
@if(PREPASS_PIPELINE)
import bevy_pbr::prepass::io::{Vertex, VertexOutput, decompress_vertex};
@if(!PREPASS_PIPELINE)
import bevy_pbr::render::{
    pbr_fragment::pbr_input_from_standard_material,
    forward_io::{Vertex, VertexOutput, FragmentOutput, decompress_vertex},
    mesh_view_bindings::view,
    pbr_functions::{apply_pbr_lighting, main_pass_post_lighting_processing},
};

struct VehicleParams {
    // x : nuit (0 jour → 1 nuit), y : intensité des lumières.
    lighting: vec4<f32>,
    // Ciel à l'horizon et au zénith (reflets de carrosserie).
    horizon: vec4<f32>,
    zenith: vec4<f32>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(100) var layers: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(101) var layers_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(102) var<uniform> params: VehicleParams;
@group(constants::MATERIAL_BIND_GROUP) @binding(103) var masks: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(104) var masks_sampler: sampler;

// Roue : roulement autour de l'essieu (X), puis braquage (Y) de l'avant.
fn turn_wheel(v: vec3<f32>, roll: f32, steer: f32) -> vec3<f32> {
    let cr = cos(roll);
    let sr = sin(roll);
    let r = vec3<f32>(v.x, v.y * cr - v.z * sr, v.y * sr + v.z * cr);
    let cs = cos(steer);
    let ss = sin(steer);
    return vec3<f32>(r.x * cs - r.z * ss, r.y, r.x * ss + r.z * cs);
}

@vertex
fn vertex(vertex_in: Vertex) -> VertexOutput {
    var out: VertexOutput;
    var vertex = decompress_vertex(vertex_in, vertex_in.instance_index);
    let tag = mesh_functions::get_tag(vertex_in.instance_index);
    let hub = vertex.color;
    if (hub.w > 0.5) {
        let roll = f32((tag >> 19u) & 127u) / 128.0 * 6.2831853;
        var steer = 0.0;
        if (hub.w > 1.5) {
            steer = (f32((tag >> 26u) & 31u) - 16.0) / 15.0 * 0.6;
        }
        vertex.position = turn_wheel(vertex.position - hub.xyz, roll, steer) + hub.xyz;
        @if(!PREPASS_PIPELINE || NORMAL_PREPASS_OR_DEFERRED_PREPASS) {
            vertex.normal = turn_wheel(vertex.normal, roll, steer);
        }
    }
    let world_from_local = mesh_functions::get_world_from_local(vertex_in.instance_index);
    @if(!PREPASS_PIPELINE || NORMAL_PREPASS_OR_DEFERRED_PREPASS) {
        out.world_normal = mesh_functions::mesh_normal_local_to_world(vertex.normal, vertex_in.instance_index);
    }
    out.world_position = mesh_functions::mesh_position_local_to_world(world_from_local, vec4<f32>(vertex.position, 1.0));
    out.position = position_world_to_clip(out.world_position.xyz);
    @if(UNCLIPPED_DEPTH_ORTHO_EMULATION) {
        out.unclipped_depth = out.position.z;
        out.position.z = min(out.position.z, 1.0);
    }
    out.uv = vertex.uv;
    out.color = vertex.color;
    @if(VERTEX_OUTPUT_INSTANCE_INDEX)
    out.instance_index = vertex_in.instance_index;
    @if(VISIBILITY_RANGE_DITHER)
    out.visibility_range_dither = mesh_functions::get_visibility_range_dither_level(
        vertex_in.instance_index, world_from_local[3]);
    return out;
}

@if(!PREPASS_PIPELINE)
fn to_linear(c: vec3<f32>) -> vec3<f32> {
    return pow(c, vec3<f32>(2.2));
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
    let texel = textureSample(layers, layers_sampler, in.uv, layer).rgb;
    let mask = textureSample(masks, masks_sampler, in.uv, layer).rgb;
    let paint = to_linear(vec3<f32>(f32(tag & 31u), f32((tag >> 5u) & 31u), f32((tag >> 10u) & 31u)) / 31.0);
    let painted = smoothstep(0.3, 0.7, mask.r);
    let glass = smoothstep(0.25, 0.4, mask.b) * (1.0 - smoothstep(0.6, 0.75, mask.b));
    let optic = smoothstep(0.7, 0.85, mask.b);

    let albedo = mix(texel, texel * paint, painted);
    pbr_input.material.base_color = vec4<f32>(albedo, 1.0);
    pbr_input.material.perceptual_roughness = clamp(mask.g, 0.08, 1.0);
    pbr_input.material.reflectance = vec3<f32>(mix(0.4, 0.6, max(glass, painted)));

    // Optiques : rouges = feux arrière (et stops), claires = phares.
    let night = params.lighting.x;
    let braking = f32(tag >> 31u);
    let red = smoothstep(0.1, 0.3, texel.r - max(texel.g, texel.b)) * step(max(texel.g, texel.b), texel.r * 0.45);
    let white = smoothstep(0.04, 0.2, min(texel.r, min(texel.g, texel.b)));
    let tail = red * (braking * mix(2.5, 14.0, night) + night * 5.0);
    let head = white * night * 26.0;
    let emissive = optic * (vec3<f32>(1.0, 0.05, 0.03) * tail + vec3<f32>(1.0, 0.93, 0.82) * head) * params.lighting.y;
    pbr_input.material.emissive = vec4<f32>(emissive, 1.0);

    var color = apply_pbr_lighting(pbr_input);

    // Reflet du ciel sur le vernis et les vitres, dosé par Fresnel.
    let to_eye = normalize(view.world_position.xyz - in.world_position.xyz);
    let n = normalize(pbr_input.N);
    let n_dot_v = clamp(dot(n, to_eye), 0.0, 1.0);
    let fresnel = 0.05 + 0.95 * pow(1.0 - n_dot_v, 5.0);
    let r = reflect(-to_eye, n);
    let sky = mix(params.horizon.rgb, params.zenith.rgb, pow(clamp(r.y, 0.0, 1.0), 0.6)) * smoothstep(-0.25, 0.1, r.y);
    let coat = max(painted * 0.75, glass);
    color = vec4<f32>(mix(color.rgb, sky, fresnel * coat * 0.8), color.a);

    var out: FragmentOutput;
    out.color = main_pass_post_lighting_processing(pbr_input, color);
    return out;
}
