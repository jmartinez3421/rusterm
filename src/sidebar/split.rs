//! Paneles que comparten la ventana. Puro: un eje y una lista con pesos, sin anidar.

use serde::{Deserialize, Serialize};

use super::workspace::TabId;

pub const MAX_PANES: usize = 4;
/// Parte mínima que puede ocupar un panel al arrastrar el separador.
const MIN_WEIGHT: f32 = 0.1;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Axis {
    /// Uno al lado de otro.
    Row,
    /// Uno encima de otro.
    Column,
}

impl Axis {
    pub fn flipped(self) -> Self {
        match self {
            Self::Row => Self::Column,
            Self::Column => Self::Row,
        }
    }
}

/// Lado de un panel en el que se coloca otro.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    Left,
    Right,
    Top,
    Bottom,
}

impl Edge {
    pub fn axis(self) -> Axis {
        match self {
            Self::Left | Self::Right => Axis::Row,
            Self::Top | Self::Bottom => Axis::Column,
        }
    }

    fn is_before(self) -> bool {
        matches!(self, Self::Left | Self::Top)
    }

    /// Lado más cercano a un punto del panel, con `x` e `y` de 0 a 1. `axis` limita las opciones.
    pub fn nearest(x: f32, y: f32, axis: Option<Axis>) -> Self {
        [
            (Self::Left, x),
            (Self::Right, 1. - x),
            (Self::Top, y),
            (Self::Bottom, 1. - y),
        ]
        .into_iter()
        .filter(|(edge, _)| axis.is_none_or(|axis| edge.axis() == axis))
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map_or(Self::Right, |(edge, _)| edge)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pane {
    pub tab: TabId,
    /// Parte del total que ocupa.
    pub weight: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Split {
    pub axis: Axis,
    panes: Vec<Pane>,
    /// Último panel usado: el que recibe el teclado al volver al grupo.
    pub focused: TabId,
}

impl Split {
    /// Ajusta los pesos para que sumen 1. `None` si no hay entre 2 y `MAX_PANES` paneles.
    pub fn new(axis: Axis, mut panes: Vec<Pane>) -> Option<Self> {
        if !(2..=MAX_PANES).contains(&panes.len()) {
            return None;
        }
        let valid = |pane: &Pane| pane.weight.is_finite() && pane.weight >= MIN_WEIGHT / 2.;
        if !panes.iter().all(valid) {
            panes.iter_mut().for_each(|pane| pane.weight = 1.);
        }
        let total: f32 = panes.iter().map(|pane| pane.weight).sum();
        panes.iter_mut().for_each(|pane| pane.weight /= total);
        Some(Self {
            axis,
            focused: panes[0].tab,
            panes,
        })
    }

    /// Cambia las terminales, en orden, conservando los pesos.
    pub(super) fn assign(&mut self, tabs: &[TabId]) -> bool {
        if tabs.len() != self.panes.len() {
            return false;
        }
        for (pane, tab) in self.panes.iter_mut().zip(tabs) {
            pane.tab = *tab;
        }
        self.focused = tabs[0];
        true
    }

    pub fn panes(&self) -> &[Pane] {
        &self.panes
    }

    pub fn position(&self, tab: TabId) -> Option<usize> {
        self.panes.iter().position(|pane| pane.tab == tab)
    }

    pub fn equalize(&mut self) {
        let weight = 1. / self.panes.len() as f32;
        self.panes.iter_mut().for_each(|pane| pane.weight = weight);
    }

    /// Coloca `tab` junto a `target`, con todos los paneles iguales.
    pub(super) fn insert(&mut self, tab: TabId, target: TabId, edge: Edge) {
        let position = self.position(target).unwrap_or(self.panes.len() - 1);
        let position = position + usize::from(!edge.is_before());
        self.panes.insert(position, Pane { tab, weight: 0. });
        self.equalize();
    }

    /// Quita un panel y reparte su sitio. Devuelve `false` si ya no queda división.
    pub(super) fn remove(&mut self, tab: TabId) -> bool {
        self.panes.retain(|pane| pane.tab != tab);
        if self.focused == tab
            && let Some(first) = self.panes.first()
        {
            self.focused = first.tab;
        }
        let total: f32 = self.panes.iter().map(|pane| pane.weight).sum();
        self.panes.iter_mut().for_each(|pane| pane.weight /= total);
        self.panes.len() >= 2
    }

    /// Lleva el separador que sigue al panel `index` a la posición `at`, de 0 a 1.
    pub fn resize(&mut self, index: usize, at: f32) {
        if index + 1 >= self.panes.len() {
            return;
        }
        let start: f32 = self.panes[..index].iter().map(|pane| pane.weight).sum();
        let both = self.panes[index].weight + self.panes[index + 1].weight;
        let minimum = MIN_WEIGHT.min(both / 2.);
        let weight = (at - start).clamp(minimum, both - minimum);
        self.panes[index].weight = weight;
        self.panes[index + 1].weight = both - weight;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn split(tabs: &[TabId]) -> Split {
        let panes = tabs.iter().map(|tab| Pane {
            tab: *tab,
            weight: 1.,
        });
        Split::new(Axis::Row, panes.collect()).unwrap()
    }

    fn weights(split: &Split) -> Vec<f32> {
        let round = |pane: &Pane| (pane.weight * 100.).round() / 100.;
        split.panes.iter().map(round).collect()
    }

    #[test]
    fn the_nearest_edge_respects_the_axis() {
        assert_eq!(Edge::nearest(0.1, 0.5, None), Edge::Left);
        assert_eq!(Edge::nearest(0.6, 0.95, None), Edge::Bottom);
        assert_eq!(Edge::nearest(0.6, 0.95, Some(Axis::Row)), Edge::Right);
        assert_eq!(Edge::nearest(0.1, 0.4, Some(Axis::Column)), Edge::Top);
    }

    #[test]
    fn dividers_move_only_their_neighbours() {
        let mut split = split(&[1, 2, 3, 4]);
        split.resize(1, 0.6);
        assert_eq!(weights(&split), [0.25, 0.35, 0.15, 0.25]);
        split.resize(1, 0.99);
        assert_eq!(weights(&split), [0.25, 0.4, 0.1, 0.25]);
        split.resize(1, -1.);
        assert_eq!(weights(&split), [0.25, 0.1, 0.4, 0.25]);
        split.resize(3, 0.5);
        split.equalize();
        assert_eq!(weights(&split), [0.25; 4]);
    }

    #[test]
    fn removing_shares_the_space() {
        let mut split = split(&[1, 2, 3]);
        split.resize(0, 0.5);
        assert!(split.remove(2));
        assert_eq!(weights(&split), [0.6, 0.4]);
        assert_eq!(split.focused, 1);
        assert!(!split.remove(1));
    }

    #[test]
    fn saved_weights_are_not_trusted() {
        let pane = |weight| Pane { tab: 1, weight };
        for bad in [f32::NAN, -1., 0.] {
            let split = Split::new(Axis::Row, vec![pane(bad), pane(0.5)]).unwrap();
            assert_eq!(weights(&split), [0.5, 0.5]);
        }
        assert!(Split::new(Axis::Row, vec![pane(1.)]).is_none());
        assert!(Split::new(Axis::Row, vec![pane(1.); 5]).is_none());
    }
}
