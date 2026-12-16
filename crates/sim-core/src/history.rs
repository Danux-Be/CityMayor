//! Annulation : pile bornée des gestes du joueur, commune à tous les outils.
//!
//! Un [`Edit`] est **un geste** : la liste de ce qu'il a changé (valeur avant
//! et après) et ce qu'il a coûté. Annuler, c'est vérifier que *tous* les
//! changements sont encore réversibles, puis les défaire dans l'ordre inverse
//! et rembourser. L'annulation est une commande comme une autre
//! (`Command::Undo`) : elle est journalisée et rejouée à l'identique.
//!
//! # Extension
//! Ajouter une variante à [`Change`] et ses deux bras dans
//! `World::can_revert` / `World::revert`. Rien d'autre ne dépend du type
//! d'outil. Les routes (règles 28) en sont l'exemple : [`Change::Roads`].

use std::collections::VecDeque;

use crate::ids::TileId;

/// Gestes annulables conservés.
pub const HISTORY_LIMIT: usize = 64;

/// Altitude d'une tuile avant et après un geste (cm).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HeightChange {
    pub tile: TileId,
    pub before: i32,
    pub after: i32,
}

/// Ce qu'un geste a modifié.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    /// Terrassement.
    Heights(Vec<HeightChange>),
    /// Peinture du sol.
    Paint(Vec<crate::paint::PaintChange>),
    /// Zonage en forme libre.
    Zones(Vec<crate::zone_shape::ZoneChange>),
    /// Routes posées, démolies ou remplacées (règles 28).
    Roads(Box<RoadEdit>),
}

/// Un geste sur les routes et le tick où il a eu lieu : un bâtiment commencé
/// depuis au bord d'une route neuve empêche de l'annuler.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoadEdit {
    pub change: crate::road::RoadChange,
    pub tick: crate::time::Tick,
}

/// Un geste du joueur.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    pub changes: Vec<Change>,
    /// Somme payée, rendue à l'annulation.
    pub cost_cents: i64,
}

/// Pile des gestes annulables, le plus récent en dernier.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct History {
    edits: VecDeque<Edit>,
}

impl History {
    /// Ajoute un geste ; le plus ancien est oublié au-delà de la limite.
    pub fn push(&mut self, edit: Edit) {
        if self.edits.len() == HISTORY_LIMIT {
            self.edits.pop_front();
        }
        self.edits.push_back(edit);
    }

    #[must_use]
    pub fn last(&self) -> Option<&Edit> {
        self.edits.back()
    }

    pub fn pop(&mut self) -> Option<Edit> {
        self.edits.pop_back()
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.edits.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.edits.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_is_bounded_and_last_in_first_out() {
        let mut history = History::default();
        for cost_cents in 0..HISTORY_LIMIT as i64 + 5 {
            history.push(Edit { changes: Vec::new(), cost_cents });
        }
        assert_eq!(history.len(), HISTORY_LIMIT);
        assert_eq!(history.pop().map(|e| e.cost_cents), Some(HISTORY_LIMIT as i64 + 4));
        assert_eq!(history.last().map(|e| e.cost_cents), Some(HISTORY_LIMIT as i64 + 3));
    }
}
