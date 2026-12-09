// Ville : façades, toits, chaussées et trottoirs.
//
// Une seule texture-tableau (`urban::LAYER_NAMES`, rendue par Blender). Par
// sommet : uv = coordonnées en répétitions de la couche, couleur RGB = teinte
// (variété des enduits, bardages, tuiles), alpha = indice de couche / 64.
//
// La nuit (`params.lighting.x`), les vitres s'allument — pas toutes : chaque
// fenêtre tire au sort son état d'après sa position, et le tirage change de
// temps en temps — et les diffuseurs des lampadaires brillent.

import bevy_pbr::render::{
    pbr_fragment::pbr_input_from_standard_material,
    forward_io::{VertexOutput, FragmentOutput},
    pbr_functions::{apply_pbr_lighting, main_pass_post_lighting_processing},
};

struct UrbanParams {
    // x : nuit (0 jour → 1 nuit), y : temps (s), z : intensité des
    // lumières (échelle d'exposition de la caméra).
    lighting: vec4<f32>,
    // x, y : neige à 0 m et 300 m.
    season: vec4<f32>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(100) var layers: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(101) var layers_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(102) var<uniform> params: UrbanParams;
// Détail : R, G = normale (X à droite, Y en haut de l'image), B = rugosité.
@group(constants::MATERIAL_BIND_GROUP) @binding(103) var details: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(104) var details_sampler: sampler;

/// Normale perturbée par la carte de détail. Nos maillages n'ont pas de
/// tangentes : le repère se déduit des dérivées de la position et des UV
/// (« cotangent frame »), ce qui gère aussi les façades vues en miroir.
/// L'image a v = 0 en haut : le « haut » de la carte est donc -dP/dv.
fn perturb_normal(n: vec3<f32>, p: vec3<f32>, uv: vec2<f32>, detail: vec2<f32>) -> vec3<f32> {
    let dp1 = dpdx(p);
    let dp2 = dpdy(p);
    let duv1 = dpdx(uv);
    let duv2 = dpdy(uv);
    let dp2perp = cross(dp2, n);
    let dp1perp = cross(n, dp1);
    let t = dp2perp * duv1.x + dp1perp * duv2.x;
    let b = dp2perp * duv1.y + dp1perp * duv2.y;
    let scale = inverseSqrt(max(max(dot(t, t), dot(b, b)), 1e-12));
    let xy = detail * 2.0 - vec2<f32>(1.0);
    let z = sqrt(max(1.0 - dot(xy, xy), 0.0));
    return normalize(t * scale * xy.x - b * scale * xy.y + n * z);
}

const LAYER_ASPHALT: i32 = 14;
const LAYER_MARKING: i32 = 15;
const LAYER_SIDEWALK: i32 = 16;
const LAYER_ARROW: i32 = 22;
const LAYER_LAWN: i32 = 18;

const LAYER_APARTMENT: i32 = 6;
const LAYER_SHOPFRONT: i32 = 7;
const LAYER_OFFICE: i32 = 8;
const LAYER_INDUSTRIAL: i32 = 9;
const LAYER_DOOR: i32 = 19;
const LAYER_LAMP: i32 = 26;
const LAYER_SIGNAL: i32 = 31;
const LAYER_CURTAIN: i32 = 36;
const LAYER_CONCRETE_GRID: i32 = 38;
const LAYER_MODERN_SHOP: i32 = 40;
const LAYER_WOOD_SHOP: i32 = 41;
const LAYER_DOCK: i32 = 42;
const LAYER_SIGNS: i32 = 45;
const LAYER_SOLAR: i32 = 46;
const LAYER_SERVICE_SIGNS: i32 = 51;

fn hash(p: vec3<f32>) -> f32 {
    return fract(sin(dot(p, vec3<f32>(127.1, 311.7, 74.7))) * 43758.5453);
}

/// Bruit de valeur lissé (plan XZ, m).
fn value_noise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = hash(vec3<f32>(i, 0.0));
    let b = hash(vec3<f32>(i + vec2<f32>(1.0, 0.0), 0.0));
    let c = hash(vec3<f32>(i + vec2<f32>(0.0, 1.0), 0.0));
    let d = hash(vec3<f32>(i + vec2<f32>(1.0, 1.0), 0.0));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

@fragment
fn fragment(
    in: VertexOutput,
    @builtin(front_facing) is_front: bool,
) -> FragmentOutput {
    var pbr_input = pbr_input_from_standard_material(in, is_front);

    let layer = i32(round(in.color.a * 64.0));
    // Feu piéton (groupe 2 ou 3) : deux optiques, la seconde prise sur le
    // verre vert (le tiers du bas) plutôt que l'orange.
    var uv = in.uv;
    if (layer == LAYER_SIGNAL && uv.x >= 2.0 && fract(uv.y) >= 1.0 / 3.0) {
        uv.y += 1.0 / 3.0;
    }
    let texel = textureSample(layers, layers_sampler, uv, layer).rgb;
    let detail = textureSample(details, details_sampler, in.uv, layer).rgb;
    var albedo = texel * in.color.rgb;
    let xz = in.world_position.xz;
    // Pelouses : plus proches de l'herbe du terrain (moins citron), et
    // inégales à grande échelle (zones plus sèches, plus drues).
    if (layer == LAYER_LAWN && in.world_normal.y > 0.5) {
        let patchy = value_noise(xz / 9.0) * 0.6 + value_noise(xz / 2.7) * 0.4;
        albedo *= vec3<f32>(0.8, 0.76, 0.6) * mix(0.8, 1.06, patchy);
        albedo = mix(albedo, albedo * vec3<f32>(1.18, 1.02, 0.7), smoothstep(0.55, 0.85, value_noise(xz / 23.0)) * 0.6);
    }
    // Chaussée : usure inégale (plaques plus claires, rapiéçages sombres
    // aux bords nets) : les grands carrefours ne sont plus des aplats.
    if (layer == LAYER_ASPHALT && in.world_normal.y > 0.5) {
        let wear = value_noise(xz / 14.0) * 0.6 + value_noise(xz / 4.5) * 0.4;
        albedo *= mix(0.8, 1.12, wear);
        let patch_cell = floor(xz / 7.0);
        let local = fract(xz / 7.0);
        let size = 0.25 + 0.4 * hash(vec3<f32>(patch_cell, 3.0));
        let inside = step(abs(local.x - 0.5), size * 0.5) * step(abs(local.y - 0.5), size * 0.35);
        albedo *= 1.0 - 0.24 * inside * step(0.72, hash(vec3<f32>(patch_cell, 1.0)));
    }
    // Façades : coulures verticales discrètes (pluie, salissures).
    if (in.world_normal.y < 0.3 && layer != LAYER_LAMP && layer != LAYER_SIGNAL && layer != LAYER_SIGNS && layer != LAYER_SERVICE_SIGNS) {
        let along = dot(xz, vec2<f32>(-in.world_normal.z, in.world_normal.x));
        let streak = value_noise(vec2<f32>(along / 0.9, in.world_position.y / 9.0));
        albedo *= mix(1.0, 0.9, smoothstep(0.55, 0.95, streak));
    }
    // Neige sur ce qui regarde le ciel ; les chaussées sont déneigées.
    var cover = mix(params.season.x, params.season.y, clamp(in.world_position.y / 300.0, 0.0, 1.0));
    cover *= smoothstep(0.45, 0.8, in.world_normal.y);
    if (layer == LAYER_ASPHALT || layer == LAYER_MARKING || layer == LAYER_ARROW) {
        cover *= 0.06;
    } else if (layer == LAYER_SIDEWALK) {
        cover *= 0.45;
    } else if (layer == LAYER_LAMP || layer == LAYER_SIGNAL) {
        cover = 0.0;
    }
    albedo = mix(albedo, vec3<f32>(0.82, 0.85, 0.9), cover * 0.92);
    pbr_input.material.base_color = vec4<f32>(albedo, 1.0);

    // Relief et rugosité modélisés dans Blender : le soleil du jeu fait
    // ressortir briques, tuiles et encadrements selon l'heure.
    let n = perturb_normal(normalize(in.world_normal), in.world_position.xyz, in.uv, detail.rg);
    pbr_input.N = n;
    let roughness = clamp(detail.b, 0.08, 1.0);
    pbr_input.material.perceptual_roughness = roughness;
    // Les vitres (rugosité modélisée très faible) réfléchissent davantage.
    let glassy = smoothstep(0.22, 0.14, roughness);
    pbr_input.material.reflectance = vec3<f32>(mix(0.3, 0.6, glassy));

    let night = params.lighting.x;
    var emissive = vec3<f32>(0.0);
    if (night > 0.001) {
        if (layer == LAYER_LAMP) {
            emissive = vec3<f32>(1.0, 0.78, 0.5) * 40.0;
        } else if (layer == LAYER_SIGNS || layer == LAYER_SERVICE_SIGNS) {
            // Enseignes lumineuses : le pictogramme clair domine.
            emissive = texel * 3.0;
        } else if (layer != LAYER_SOLAR && in.world_normal.y < 0.5) {
            // Une « fenêtre » = une case de 1,5 m × 3 m de la façade.
            let cell = floor(in.world_position.xyz / vec3<f32>(1.5, 3.0, 1.5));
            let epoch = floor(params.lighting.y / 45.0 + hash(cell) * 7.0);
            let roll = hash(cell + vec3<f32>(epoch * 0.37, 0.0, 0.0));
            var chance = 0.45;
            var tint = vec3<f32>(1.0, 0.72, 0.42);
            if (layer == LAYER_SHOPFRONT || layer == LAYER_MODERN_SHOP || layer == LAYER_WOOD_SHOP) {
                chance = 0.9;
                tint = vec3<f32>(1.0, 0.88, 0.7);
            } else if (layer == LAYER_OFFICE || (layer >= LAYER_CURTAIN && layer <= LAYER_CONCRETE_GRID)) {
                chance = 0.6;
                tint = vec3<f32>(0.85, 0.92, 1.0);
            } else if (layer == LAYER_INDUSTRIAL || layer == LAYER_DOOR || layer == LAYER_DOCK) {
                chance = 0.3;
                tint = vec3<f32>(0.95, 0.9, 0.75);
            } else if (layer == LAYER_APARTMENT) {
                chance = 0.5;
            }
            let lit = step(roll, chance);
            let strength = mix(3.0, 7.0, hash(cell + vec3<f32>(5.1, 2.3, 9.7)));
            emissive = tint * glassy * lit * strength;
        }
        emissive *= night * params.lighting.z;
    }
    if (layer == LAYER_SIGNAL) {
        // Feux : u = groupe (axe du carrefour) + position sur la face,
        // v = graine du carrefour + position. Cycle de 40 s, les deux axes
        // décalés d'un demi-cycle : vert 17 s, orange 3 s, rouge 20 s.
        // Groupe 2 ou 3 : feu piéton du bras de groupe 0 ou 1 (deux
        // optiques : bonhomme rouge en haut, vert en bas), vert pendant le
        // rouge des voitures, clignotant ses 5 dernières secondes.
        let raw = floor(in.uv.x);
        let walk = raw >= 2.0;
        let group = raw - select(0.0, 2.0, walk);
        let seed = floor(in.uv.y);
        let v = fract(in.uv.y);
        let phase = (params.lighting.y + fract(seed * 0.618) * 40.0 + group * 20.0) % 40.0;
        var slot = 0.0; // 0 rouge (en haut), 1 orange, 2 vert (en bas)
        if (walk) {
            if (phase >= 20.0 && (phase < 35.0 || fract(phase) < 0.5)) {
                slot = 2.0;
            }
        } else if (phase < 17.0) {
            slot = 2.0;
        } else if (phase < 20.0) {
            slot = 1.0;
        }
        // Feu piéton : l'optique du bas (vert) est la deuxième.
        let lens_slot = select(slot, min(slot, 1.0), walk);
        let here = step(abs(floor(v * 3.0) - lens_slot), 0.5);
        // (`v` vient de `in.uv` : position sur la face, pas sur la texture.)
        let lens = smoothstep(0.08, 0.2, max(texel.r, max(texel.g, texel.b)));
        var color = vec3<f32>(1.0, 0.06, 0.03);
        if (slot == 1.0) {
            color = vec3<f32>(1.0, 0.5, 0.04);
        } else if (slot == 2.0) {
            color = vec3<f32>(0.1, 1.0, 0.45);
        }
        emissive = color * here * lens * mix(6.0, 20.0, night) * params.lighting.z;
    }
    pbr_input.material.emissive = vec4<f32>(emissive, 1.0);

    var out: FragmentOutput;
    out.color = apply_pbr_lighting(pbr_input);
    out.color = main_pass_post_lighting_processing(pbr_input, out.color);
    return out;
}
