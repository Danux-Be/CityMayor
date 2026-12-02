// Sol : mélange de huit textures photographiques (Poly Haven, CC0).
//
// Poids par sommet (calculés dans `nature::splat_weights`) :
//   couleur RGBA = prairie, herbe sèche, sous-bois, roche
//   uv           = sable, neige ; uv_b = terre, gravier
// Chaque couche a sa couleur, sa normale et sa hauteur. Le mélange se fait par
// hauteur (les cailloux sortent du sable, l'herbe pousse entre eux), avec un
// bruit qui brouille le bord des tuiles. La roche est projetée sur trois axes.
// Contre la répétition, chaque lecture mélange deux décalages tirés d'un bruit
// lent : sans cela, une photo mi-verte mi-rousse dessine des bandes.

import bevy_pbr::render::{
    pbr_fragment::pbr_input_from_standard_material,
    forward_io::{VertexOutput, FragmentOutput},
    pbr_functions::{apply_pbr_lighting, main_pass_post_lighting_processing},
    mesh_view_bindings::view,
};

struct TerrainParams {
    // Taille d'une répétition (m) des couches 0..3, 4..5 et 6..7.
    scales_a: vec4<f32>,
    // z : détail (0 = préréglage Bas : couleur seule) ; w : neige et relief.
    scales_b: vec4<f32>,
    scales_c: vec4<f32>,
    // x, y : neige à 0 m et 300 m ; z : automne ; w : hiver.
    season: vec4<f32>,
    // Teinte de l'herbe du biome.
    biome: vec4<f32>,
}

@group(constants::MATERIAL_BIND_GROUP) @binding(100) var layers: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(101) var layers_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(102) var<uniform> params: TerrainParams;
// R, G : normale ; B : hauteur.
@group(constants::MATERIAL_BIND_GROUP) @binding(103) var relief: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(104) var relief_sampler: sampler;

/// Couverture de neige à une altitude (saison : x à 0 m, y à 300 m).
fn snow_cover(season: vec4<f32>, altitude: f32) -> f32 {
    return mix(season.x, season.y, clamp(altitude / 300.0, 0.0, 1.0));
}

fn luminance(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.299, 0.587, 0.114));
}

fn hash2(p: vec2<f32>) -> f32 {
    let q = fract(p * vec2<f32>(0.1031, 0.1030));
    let d = dot(q, q.yx + 33.33);
    return fract((q.x + d) * (q.y + d) * 17.17);
}

/// Bruit de valeur lisse, `0..1`.
fn noise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = mix(hash2(i), hash2(i + vec2<f32>(1.0, 0.0)), u.x);
    let b = mix(hash2(i + vec2<f32>(0.0, 1.0)), hash2(i + vec2<f32>(1.0, 1.0)), u.x);
    return mix(a, b, u.y);
}

struct Texel {
    color: vec3<f32>,
    // Normale tangente (xy) et hauteur.
    relief: vec3<f32>,
}

/// Lecture d'une couche. Les gradients viennent de l'appelant : on peut sauter
/// une couche absente sans perdre les niveaux de détail.
fn sample_layer(layer: i32, uv: vec2<f32>, dx: vec2<f32>, dy: vec2<f32>) -> Texel {
    var t: Texel;
    if (params.scales_b.z < 0.5) {
        t.color = textureSampleGrad(layers, layers_sampler, uv, layer, dx, dy).rgb;
        t.relief = vec3<f32>(0.0, 0.0, luminance(t.color));
        return t;
    }
    let index = noise(uv * 0.37 + f32(layer) * 7.7) * 8.0;
    let ia = floor(index);
    let f = index - ia;
    let offset_a = sin(vec2<f32>(3.0, 7.0) * ia);
    let offset_b = sin(vec2<f32>(3.0, 7.0) * (ia + 1.0));
    let ca = textureSampleGrad(layers, layers_sampler, uv + offset_a, layer, dx, dy).rgb;
    let cb = textureSampleGrad(layers, layers_sampler, uv + offset_b, layer, dx, dy).rgb;
    let w = smoothstep(0.2, 0.8, f - 0.1 * dot(ca - cb, vec3<f32>(1.0)));
    let ra = textureSampleGrad(relief, relief_sampler, uv + offset_a, layer, dx, dy).rgb;
    let rb = textureSampleGrad(relief, relief_sampler, uv + offset_b, layer, dx, dy).rgb;
    let r = mix(ra, rb, w);
    t.color = mix(ca, cb, w);
    // De loin, la photo s'efface vers sa couleur moyenne : plus de trame.
    let span = max(length(dx), length(dy));
    let mean = textureSampleLevel(layers, layers_sampler, uv, layer, 10.0).rgb;
    t.color = mix(t.color, mean, 0.8 * smoothstep(0.004, 0.03, span));
    t.relief = vec3<f32>(r.xy * 2.0 - vec2<f32>(1.0), r.z);
    return t;
}

fn scale_of(layer: i32) -> f32 {
    if (layer < 4) { return params.scales_a[layer]; }
    if (layer < 6) { return params.scales_b[layer - 4]; }
    return params.scales_c[layer - 6];
}

@fragment
fn fragment(
    in: VertexOutput,
    @builtin(front_facing) is_front: bool,
) -> FragmentOutput {
    var pbr_input = pbr_input_from_standard_material(in, is_front);

    let p = in.world_position.xyz;
    let n = normalize(in.world_normal);
    let dpx = dpdx(p);
    let dpy = dpdy(p);
    let distance = length(view.world_position.xyz - p);
    let detailed = params.scales_b.z >= 0.5;

    // Bruits partagés : bord des taches (quelques mètres) et variations larges.
    let fine = noise(p.xz * 0.45) * 0.6 + noise(p.xz * 1.7) * 0.4;
    let broad = noise(p.xz * 0.013) * 0.6 + noise(p.xz * 0.047) * 0.4;

    let w_in = array<f32, 8>(in.color.r, in.color.g, in.color.b, in.color.a, in.uv.x, in.uv.y, in.uv_b.x, in.uv_b.y);
    var scores = array<f32, 8>(-1.0, -1.0, -1.0, -1.0, -1.0, -1.0, -1.0, -1.0);
    var colors = array<vec3<f32>, 8>();
    var bumps = array<vec3<f32>, 8>();
    var best = -1.0;
    for (var i = 0; i < 8; i++) {
        let w = max(w_in[i], 0.0);
        if (w < 0.012) { continue; }
        let s = scale_of(i);
        var t: Texel;
        if (i == 3 && detailed) {
            // Roche : trois projections, pas d'étirement sur les falaises.
            var blend = pow(abs(n), vec3<f32>(5.0));
            blend /= blend.x + blend.y + blend.z;
            t.color = vec3<f32>(0.0);
            t.relief = vec3<f32>(0.0);
            var bump = vec3<f32>(0.0);
            if (blend.x > 0.04) {
                let q = sample_layer(3, vec2<f32>(p.z, -p.y) / s, vec2<f32>(dpx.z, -dpx.y) / s, vec2<f32>(dpy.z, -dpy.y) / s);
                t.color += q.color * blend.x;
                t.relief.z += q.relief.z * blend.x;
                bump += vec3<f32>(0.0, q.relief.y, q.relief.x) * blend.x;
            }
            if (blend.y > 0.04) {
                let q = sample_layer(3, p.xz / s, dpx.xz / s, dpy.xz / s);
                t.color += q.color * blend.y;
                t.relief.z += q.relief.z * blend.y;
                bump += vec3<f32>(q.relief.x, 0.0, -q.relief.y) * blend.y;
            }
            if (blend.z > 0.04) {
                let q = sample_layer(3, vec2<f32>(p.x, -p.y) / s, vec2<f32>(dpx.x, -dpx.y) / s, vec2<f32>(dpy.x, -dpy.y) / s);
                t.color += q.color * blend.z;
                t.relief.z += q.relief.z * blend.z;
                bump += vec3<f32>(q.relief.x, q.relief.y, 0.0) * blend.z;
            }
            // Strates : la teinte change avec l'altitude.
            let strata = noise(vec2<f32>(p.y * 0.35 + broad * 4.0, 3.0));
            colors[i] = t.color * mix(0.86, 1.10, strata);
            bumps[i] = bump;
        } else {
            t = sample_layer(i, p.xz / s, dpx.xz / s, dpy.xz / s);
            colors[i] = t.color;
            bumps[i] = vec3<f32>(t.relief.x, 0.0, -t.relief.y);
        }
        // Le bruit ne joue qu'à la limite entre deux couches.
        let edge = 4.0 * w * (1.0 - w);
        scores[i] = w + ((t.relief.z - 0.5) * 0.55 + (fine - 0.5) * 0.5) * edge;
        best = max(best, scores[i]);
    }
    // Mélange par hauteur : seules comptent les couches proches de la plus haute.
    let depth = mix(0.12, 0.35, smoothstep(150.0, 1500.0, distance));
    var weights = array<f32, 8>(0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
    var total = 0.0;
    for (var i = 0; i < 8; i++) {
        weights[i] = max(scores[i] - best + depth, 0.0) * step(-0.99, scores[i]);
        total += weights[i];
    }
    total = max(total, 1e-5);
    let tint = params.biome.rgb;
    // Sous-bois : la photo est un tapis de feuilles mortes orangé ; sous une
    // canopée, vu d'avion, le sol est sombre et verdâtre.
    // De loin, les cimes manquent vues d'aplomb : le sol prend leur couleur.
    let floor_grey = luminance(colors[2]);
    let canopy_green = mix(0.45, 0.85, smoothstep(150.0, 900.0, distance));
    colors[2] = mix(colors[2] * vec3<f32>(0.45, 0.58, 0.36), floor_grey * vec3<f32>(0.24, 0.34, 0.15), canopy_green) * tint;
    colors[0] *= tint;
    colors[1] *= mix(vec3<f32>(1.0), tint, 0.5);
    // Terre : la photo est une argile rouge, on la ramène au brun.
    colors[6] = mix(colors[6], luminance(colors[6]) * vec3<f32>(1.12, 0.96, 0.72), 0.75);
    colors[7] *= vec3<f32>(0.74, 0.72, 0.66);
    var albedo = vec3<f32>(0.0);
    var bump = vec3<f32>(0.0);
    for (var i = 0; i < 8; i++) {
        albedo += colors[i] * (weights[i] / total);
        bump += bumps[i] * (weights[i] / total);
    }

    // Herbe : rousse en automne, terne en hiver (prairie et sous-bois).
    let grass = (weights[0] + weights[1] + weights[2]) / total;
    let grey = luminance(albedo);
    albedo = mix(albedo, vec3<f32>(grey * 1.35, grey * 1.08, grey * 0.55), grass * params.season.z * 0.45);
    albedo = mix(albedo, vec3<f32>(grey * 1.2, grey * 1.08, grey * 0.78), grass * params.season.w * 0.65);

    // Neige de saison : sur le plat d'abord, moins sous les arbres, les creux
    // de la texture les derniers ; jamais sur le bord de l'eau.
    let canopy = weights[2] / total;
    let fallen = snow_cover(params.season, p.y) * smoothstep(0.55, 0.8, n.y) * smoothstep(0.1, 0.8, p.y);
    let white = smoothstep(0.0, 0.35, fallen - luminance(albedo) * 0.6 * (1.0 - fallen)) * (1.0 - canopy * 0.3) * mix(0.93, 1.0, broad);
    var powder = vec3<f32>(0.80, 0.84, 0.90);
    if (white > 0.01) {
        powder = mix(sample_layer(5, p.xz / params.scales_b.y, dpx.xz / params.scales_b.y, dpy.xz / params.scales_b.y).color, powder, 0.5);
    }
    albedo = mix(albedo, powder * mix(0.90, 1.03, broad), white);

    // Variations larges (prairies plus ou moins vertes), indispensables vues
    // d'avion pour éviter un tapis uniforme.
    albedo *= mix(0.84, 1.14, broad);
    albedo *= mix(vec3<f32>(1.0), mix(vec3<f32>(1.06, 1.0, 0.88), vec3<f32>(0.95, 1.02, 0.98), noise(p.xz * 0.0042)), grass);

    // Berges humides : le sol s'assombrit près de l'eau.
    let wet = 1.0 - smoothstep(-0.2, 0.9, p.y);
    albedo *= mix(1.0, 0.62, wet);

    pbr_input.material.base_color = vec4<f32>(albedo, 1.0);
    if (detailed) {
        let strength = mix(0.9, 0.25, white) * (1.0 - smoothstep(500.0, 2500.0, distance));
        pbr_input.N = normalize(n + bump * strength);
    }
    // La neige et la roche mouillée brillent un peu, l'herbe pas du tout.
    let snow = max(weights[5] / total, white);
    pbr_input.material.perceptual_roughness = mix(mix(0.93, 0.62, snow), 0.45, wet * 0.6);
    pbr_input.material.reflectance = vec3<f32>(mix(0.25, 0.45, snow));

    var out: FragmentOutput;
    out.color = apply_pbr_lighting(pbr_input);
    out.color = main_pass_post_lighting_processing(pbr_input, out.color);
    return out;
}
