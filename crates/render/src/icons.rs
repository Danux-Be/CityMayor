//! Icônes de l'interface : un atlas de pictogrammes blancs (dessins
//! originaux, `tools/ui/make_icons.py`), teintés à l'affichage.
//!
//! L'atlas est chargé une fois sous une poignée fixe ([`ATLAS`]) : n'importe
//! quel écran peut poser une icône sans transporter de ressource.

use bevy::asset::{RenderAssetUsages, uuid_handle};
use bevy::image::{CompressedImageFormats, ImageSampler, ImageType};
use bevy::prelude::*;

/// Atlas : cases de [`CELL`] px, [`COLUMNS`] par ligne.
const ATLAS_PNG: &[u8] = include_bytes!("../assets/ui/icons.png");
/// Noms des icônes, dans l'ordre de l'atlas.
const NAMES: &str = include_str!("../assets/ui/icons.txt");
const CELL: f32 = 96.0;
const COLUMNS: usize = 10;

/// Poignée fixe de l'atlas des icônes.
pub const ATLAS: Handle<Image> = uuid_handle!("6f1c2a4e-8d3b-4c55-9a71-3e2b0c9d4f18");

/// Vignettes des services (`tools/ui/make_thumbnails.sh`) : cases de
/// [`THUMB`] px, [`THUMB_COLUMNS`] par ligne, noms dans l'ordre.
const THUMBS_JPG: &[u8] = include_bytes!("../assets/ui/services.jpg");
const THUMB_NAMES: &str = include_str!("../assets/ui/services.txt");
const THUMB: f32 = 160.0;
const THUMB_COLUMNS: usize = 8;

/// Poignée fixe de l'atlas des vignettes.
pub const THUMBS: Handle<Image> = uuid_handle!("0b7d93c1-5e2a-4f6b-8c14-7a9e3d2f6b40");

/// Vignette d'un service (par son nom stable), s'il y en a une.
#[must_use]
pub fn thumbnail(slug: &str) -> Option<ImageNode> {
    let i = THUMB_NAMES.lines().position(|n| n == slug)?;
    let (x, y) = ((i % THUMB_COLUMNS) as f32 * THUMB, (i / THUMB_COLUMNS) as f32 * THUMB);
    Some(ImageNode { image: THUMBS, rect: Some(Rect::new(x, y, x + THUMB, y + THUMB)), ..default() })
}

/// Charge les atlas (au démarrage, avant tout écran).
pub fn load(images: &mut Assets<Image>) {
    let thumbs = Image::from_buffer(
        THUMBS_JPG,
        ImageType::Extension("jpg"),
        CompressedImageFormats::NONE,
        true,
        ImageSampler::linear(),
        RenderAssetUsages::RENDER_WORLD,
    )
    .expect("vignettes embarquées illisibles");
    let _ = images.insert(&THUMBS, thumbs);
    let image =
        Image::from_buffer(ATLAS_PNG, ImageType::Extension("png"), CompressedImageFormats::NONE, true, ImageSampler::linear(), RenderAssetUsages::RENDER_WORLD)
            .expect("atlas d'icônes embarqué illisible");
    let _ = images.insert(&ATLAS, image);
}

/// Rang d'une icône dans l'atlas.
#[must_use]
pub fn index(name: &str) -> Option<usize> {
    NAMES.lines().position(|n| n == name)
}

/// Image d'une icône, teintée de `color`. Une icône inconnue donne une
/// case vide (et un avertissement).
#[must_use]
pub fn image(name: &str, color: Color) -> ImageNode {
    let i = index(name).unwrap_or_else(|| {
        warn!("icône inconnue : {name}");
        usize::MAX
    });
    let rect = if i == usize::MAX {
        Rect::new(0.0, 0.0, 0.0, 0.0)
    } else {
        let (x, y) = ((i % COLUMNS) as f32 * CELL, (i / COLUMNS) as f32 * CELL);
        Rect::new(x, y, x + CELL, y + CELL)
    };
    ImageNode { image: ATLAS, color, rect: Some(rect), ..default() }
}

/// Nœud d'une icône carrée de `size` px.
#[must_use]
pub fn bundle(name: &str, size: f32, color: Color) -> (ImageNode, Node) {
    (image(name, color), Node { width: Val::Px(size), height: Val::Px(size), flex_shrink: 0.0, ..default() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_atlas_holds_every_named_icon() {
        let count = NAMES.lines().count();
        let image = Image::from_buffer(
            ATLAS_PNG,
            ImageType::Extension("png"),
            CompressedImageFormats::NONE,
            true,
            ImageSampler::linear(),
            RenderAssetUsages::RENDER_WORLD,
        )
        .expect("atlas lisible");
        let rows = count.div_ceil(COLUMNS);
        assert_eq!(image.width() as usize, COLUMNS * CELL as usize);
        assert!(image.height() as usize >= rows * CELL as usize);
        for name in ["roads", "population", "milestone", "transit_coverage"] {
            assert!(index(name).is_some(), "{name}");
        }
        // Chaque vignette porte le nom d'un service.
        for name in THUMB_NAMES.lines() {
            assert!(sim_core::ServiceKind::from_slug(name).is_some(), "vignette inconnue : {name}");
        }
        assert!(thumbnail("hospital").is_some());
        let mut seen = std::collections::HashSet::new();
        for name in NAMES.lines() {
            assert!(seen.insert(name), "icône en double : {name}");
        }
    }
}
