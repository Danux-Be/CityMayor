//! Aspect des saisons, sans Bevy : neige au sol, feuillage d'automne, herbe
//! d'hiver, déduits du climat de la simulation.

use sim_core::{Climate, World};

/// Quantités `0..1` lues par les shaders du sol, de la ville et des arbres.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SeasonLook {
    /// Couverture de neige à 0 m et à 300 m.
    pub snow: [f32; 2],
    /// Feuillage roux.
    pub autumn: f32,
    /// Herbe terne, feuillus clairsemés.
    pub winter: f32,
}

/// Épaisseur (mm) où le sol est entièrement blanc.
const FULL_SNOW_MM: f32 = 80.0;

fn ramp(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

impl SeasonLook {
    /// Sans climat : l'été, tel que les cartes d'origine.
    #[must_use]
    pub fn of(world: &World) -> Self {
        let Some(climate) = world.climate() else { return Self::default() };
        let year = Climate::year_permille(world.calendar(), world.current_tick()) as f32 / 1_000.0;
        // Les climats doux changent peu de couleurs.
        let cold = ramp(16.0, 10.0, climate.params().mean_dc as f32 / 10.0);
        let autumn = ramp(0.70, 0.80, year) * (1.0 - ramp(0.87, 0.95, year));
        let winter = ramp(0.87, 0.95, year).max(1.0 - ramp(0.17, 0.27, year));
        Self {
            snow: climate.snow_mm().map(|mm| (mm as f32 / FULL_SNOW_MM).min(1.0)),
            autumn: autumn * cold,
            winter: winter * cold,
        }
    }

    /// Aspect forcé par `CITYMAYOR_SEASON=winter` (ou `autumn`), pour les
    /// captures.
    #[must_use]
    pub fn forced() -> Option<Self> {
        match std::env::var("CITYMAYOR_SEASON").as_deref() {
            Ok("winter") => Some(Self { snow: [1.0; 2], autumn: 0.0, winter: 1.0 }),
            Ok("autumn") => Some(Self { autumn: 1.0, ..Default::default() }),
            _ => None,
        }
    }

    /// Se rapproche de `target` : la neige tombe et fond en douceur à l'écran.
    #[must_use]
    pub fn towards(self, target: Self, t: f32) -> Self {
        let mix = |a: f32, b: f32| if (b - a).abs() < 0.004 { b } else { a + (b - a) * t };
        Self {
            snow: [mix(self.snow[0], target.snow[0]), mix(self.snow[1], target.snow[1])],
            autumn: mix(self.autumn, target.autumn),
            winter: mix(self.winter, target.winter),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim_core::SimConfig;

    #[test]
    fn maps_without_climate_stay_in_summer() {
        let world = World::new(SimConfig::default(), 1, sim_core::Terrain::flat(8, 8));
        assert_eq!(SeasonLook::of(&world), SeasonLook::default());
    }

    #[test]
    fn the_look_settles_exactly() {
        let target = SeasonLook { snow: [0.3, 0.9], autumn: 0.5, winter: 0.0 };
        let mut look = SeasonLook::default();
        for _ in 0..200 {
            look = look.towards(target, 0.1);
        }
        assert_eq!(look, target);
    }
}
