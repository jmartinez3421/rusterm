//! Modelo de Espacios, pines y sesiones. Puro: no conoce ventanas ni procesos.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::{
    split::{Edge, MAX_PANES, Pane, Split},
    swipe::Step,
};

pub type TabId = u64;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SpaceColor {
    #[default]
    Blue,
    Green,
    Yellow,
    Red,
    Purple,
    Cyan,
}

impl SpaceColor {
    pub fn next(self) -> Self {
        match self {
            Self::Blue => Self::Green,
            Self::Green => Self::Yellow,
            Self::Yellow => Self::Red,
            Self::Red => Self::Purple,
            Self::Purple => Self::Cyan,
            Self::Cyan => Self::Blue,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Pins,
    Sessions,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tab {
    pub id: TabId,
    /// Vacío mientras el usuario no lo cambie: entonces se muestra el título del terminal.
    pub name: String,
    pub cwd: Option<PathBuf>,
    pub command: Option<String>,
    /// Nombre de un icono incluido o un emoji.
    pub icon: Option<String>,
    /// Tiene un shell en marcha. Lo restaurado al abrir la app espera apagado hasta que se ve.
    pub live: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Space {
    pub name: String,
    pub color: SpaceColor,
    pub icon: Option<String>,
    pub pins: Vec<Tab>,
    pub sessions: Vec<Tab>,
    active: Option<TabId>,
    splits: Vec<Split>,
}

/// Fila de la barra: una terminal, o todas las de una división en el orden de sus paneles.
pub struct Row<'a> {
    pub section: Section,
    /// La que da su sitio a la fila: la primera en la barra.
    pub leader: TabId,
    pub tabs: Vec<&'a Tab>,
}

impl Space {
    pub fn new(name: impl Into<String>, color: SpaceColor) -> Self {
        Self {
            name: name.into(),
            color,
            ..Default::default()
        }
    }

    pub fn active(&self) -> Option<TabId> {
        self.active
    }

    /// Filas en el orden en que se ven.
    pub fn tabs(&self) -> impl Iterator<Item = &Tab> {
        self.pins.iter().chain(&self.sessions)
    }

    pub fn splits(&self) -> &[Split] {
        &self.splits
    }

    pub fn split_of(&self, id: TabId) -> Option<&Split> {
        self.splits
            .iter()
            .find(|split| split.position(id).is_some())
    }

    fn split_of_mut(&mut self, id: TabId) -> Option<&mut Split> {
        self.splits
            .iter_mut()
            .find(|split| split.position(id).is_some())
    }

    /// Terminales que se ven a la vez que `id`, ella incluida.
    pub fn together(&self, id: TabId) -> Vec<TabId> {
        match self.split_of(id) {
            Some(split) => split.panes().iter().map(|pane| pane.tab).collect(),
            None => vec![id],
        }
    }

    /// Filas en el orden en que se ven, con cada división una sola vez.
    pub fn rows(&self) -> Vec<Row<'_>> {
        let mut rows: Vec<Row> = Vec::new();
        let sections = [
            (Section::Pins, &self.pins),
            (Section::Sessions, &self.sessions),
        ];
        for (section, tab) in sections
            .into_iter()
            .flat_map(|(section, tabs)| tabs.iter().map(move |tab| (section, tab)))
        {
            if rows
                .iter()
                .any(|row| row.tabs.iter().any(|it| it.id == tab.id))
            {
                continue;
            }
            let ids = self.together(tab.id);
            rows.push(Row {
                section,
                leader: tab.id,
                tabs: ids
                    .iter()
                    .filter_map(|id| self.tabs().find(|tab| tab.id == *id))
                    .collect(),
            });
        }
        rows
    }

    /// Saca una terminal de su división.
    fn detach(&mut self, id: TabId) {
        self.splits
            .retain_mut(|split| split.position(id).is_none() || split.remove(id));
    }

    fn section_mut(&mut self, section: Section) -> &mut Vec<Tab> {
        match section {
            Section::Pins => &mut self.pins,
            Section::Sessions => &mut self.sessions,
        }
    }

    fn locate(&self, id: TabId) -> Option<(Section, usize)> {
        let find = |tabs: &[Tab]| tabs.iter().position(|tab| tab.id == id);
        find(&self.pins)
            .map(|index| (Section::Pins, index))
            .or_else(|| find(&self.sessions).map(|index| (Section::Sessions, index)))
    }

    /// La más cercana a `id`, primero hacia abajo: una viva o, si no queda, una sesión apagada.
    /// Los pines apagados no se encienden solos.
    fn neighbour(&self, id: TabId) -> Option<TabId> {
        let position = self.tabs().position(|tab| tab.id == id)?;
        let near = |wanted: &dyn Fn(&Tab) -> bool| {
            self.tabs()
                .skip(position + 1)
                .find(|tab| wanted(tab))
                .or_else(|| self.tabs().take(position).filter(|tab| wanted(tab)).last())
                .map(|tab| tab.id)
        };
        near(&|tab| tab.live)
            .or_else(|| near(&|tab| self.sessions.iter().any(|session| session.id == tab.id)))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Workspace {
    spaces: Vec<Space>,
    current: usize,
    pub sidebar_visible: bool,
    /// Puntos que se suman al tamaño de letra.
    pub zoom: f32,
    next_id: TabId,
}

impl Default for Workspace {
    fn default() -> Self {
        Self::new(
            vec![
                Space::new("Personal", SpaceColor::Blue),
                Space::new("Trabajo", SpaceColor::Green),
            ],
            0,
            true,
        )
    }
}

impl Workspace {
    /// Asigna identificadores a las filas de `spaces`. Siempre queda al menos un Espacio.
    pub fn new(mut spaces: Vec<Space>, current: usize, sidebar_visible: bool) -> Self {
        if spaces.is_empty() {
            spaces.push(Space::new("Personal", SpaceColor::default()));
        }
        let mut next_id = 0;
        for tab in spaces
            .iter_mut()
            .flat_map(|space| space.pins.iter_mut().chain(&mut space.sessions))
        {
            tab.id = next_id;
            next_id += 1;
        }
        Self {
            current: current.min(spaces.len() - 1),
            spaces,
            sidebar_visible,
            zoom: 0.,
            next_id,
        }
    }

    pub fn spaces(&self) -> &[Space] {
        &self.spaces
    }

    pub fn current(&self) -> usize {
        self.current
    }

    pub fn space(&self) -> &Space {
        &self.spaces[self.current]
    }

    fn space_mut(&mut self) -> &mut Space {
        &mut self.spaces[self.current]
    }

    pub fn tab(&self, id: TabId) -> Option<&Tab> {
        self.spaces
            .iter()
            .flat_map(Space::tabs)
            .find(|tab| tab.id == id)
    }

    /// Queda algo abierto. Los pines apagados no cuentan: siempre están ahí.
    pub fn has_open(&self) -> bool {
        self.spaces
            .iter()
            .any(|space| !space.sessions.is_empty() || space.pins.iter().any(|tab| tab.live))
    }

    /// Fila activa de un Espacio al restaurarlo, por su posición.
    pub fn restore_active(&mut self, space: usize, position: usize) {
        if let Some(space) = self.spaces.get_mut(space) {
            let active = space.tabs().nth(position).map(|tab| tab.id);
            space.active = active;
        }
    }

    /// Recuerda dónde está una sesión, para reabrirla ahí. Un pin conserva su carpeta.
    pub fn set_session_cwd(&mut self, id: TabId, cwd: PathBuf) {
        let mut sessions = self.spaces.iter_mut().flat_map(|space| &mut space.sessions);
        if let Some(tab) = sessions.find(|tab| tab.id == id) {
            tab.cwd = Some(cwd);
        }
    }

    /// Añade una sesión al Espacio actual y la activa.
    pub fn open(&mut self, cwd: Option<PathBuf>) -> TabId {
        let id = self.next_id;
        self.next_id += 1;
        let space = self.space_mut();
        space.sessions.push(Tab {
            id,
            cwd,
            live: true,
            ..Default::default()
        });
        space.active = Some(id);
        id
    }

    /// Activa una terminal del Espacio actual. Se encienden ella y las que se ven a su lado.
    pub fn activate(&mut self, id: TabId) -> bool {
        let space = self.space_mut();
        if space.locate(id).is_none() {
            return false;
        }
        for id in space.together(id) {
            if let Some((section, index)) = space.locate(id) {
                space.section_mut(section)[index].live = true;
            }
        }
        if let Some(split) = space.split_of_mut(id) {
            split.focused = id;
        }
        space.active = Some(id);
        true
    }

    /// Cierra una terminal de cualquier Espacio. Los pines se apagan; las sesiones desaparecen.
    pub fn close(&mut self, id: TabId) {
        for space in &mut self.spaces {
            let Some((section, index)) = space.locate(id) else {
                continue;
            };
            // Al cerrar un panel se sigue en la misma división.
            let panes = space.together(id);
            let beside = panes.iter().position(|pane| *pane == id).and_then(|index| {
                let previous = index.checked_sub(1).and_then(|index| panes.get(index));
                panes.get(index + 1).or(previous).copied()
            });
            let next = beside.or_else(|| space.neighbour(id));
            space.detach(id);
            match section {
                Section::Pins => space.pins[index].live = false,
                Section::Sessions => {
                    space.sessions.remove(index);
                }
            }
            if space.active == Some(id) {
                space.active = next;
            }
            return;
        }
    }

    /// Fija la sesión, guardando el nombre y el directorio con los que se ve ahora.
    pub fn pin(&mut self, id: TabId, name: String, cwd: Option<PathBuf>) {
        let space = self.space_mut();
        if let Some((Section::Sessions, index)) = space.locate(id) {
            let tab = space.sessions.remove(index);
            space.pins.push(Tab {
                name,
                cwd: cwd.or(tab.cwd),
                ..tab
            });
        }
    }

    /// Suelta un pin: si está en marcha sigue como sesión y, si no, desaparece.
    pub fn unpin(&mut self, id: TabId) {
        let space = self.space_mut();
        if let Some((Section::Pins, index)) = space.locate(id) {
            let tab = space.pins.remove(index);
            if tab.live {
                space.sessions.insert(0, tab);
            } else {
                space.detach(id);
            }
        }
    }

    /// Reordena dentro de una sección. `before` ausente significa al final.
    pub fn reorder(&mut self, id: TabId, before: Option<TabId>) {
        let space = self.space_mut();
        let Some((section, index)) = space.locate(id) else {
            return;
        };
        if before == Some(id) {
            return;
        }
        let tabs = space.section_mut(section);
        let tab = tabs.remove(index);
        let target = before
            .and_then(|before| tabs.iter().position(|tab| tab.id == before))
            .unwrap_or(tabs.len());
        tabs.insert(target, tab);
    }

    /// Terminales que se están viendo.
    pub fn visible(&self) -> Vec<TabId> {
        let space = self.space();
        space
            .active()
            .map(|id| space.together(id))
            .unwrap_or_default()
    }

    /// Se puede colocar `id` junto a `target`: caben, y no son la misma.
    pub fn can_join(&self, id: TabId, target: TabId) -> bool {
        let together = self.space().together(target);
        id != target
            && self.space().locate(id).is_some()
            && self.space().locate(target).is_some()
            && (together.contains(&id) || together.len() < MAX_PANES)
    }

    /// Coloca `id` al lado de `target` y la activa. Cada una sigue en su sección.
    pub fn join(&mut self, id: TabId, target: TabId, edge: Edge) -> bool {
        if !self.can_join(id, target) {
            return false;
        }
        let space = self.space_mut();
        space.detach(id);
        match space.split_of_mut(target) {
            Some(split) => split.insert(id, target, edge),
            None => {
                let alone = Pane {
                    tab: target,
                    weight: 1.,
                };
                // Un panel solo no es una división válida: se crea ya con los dos.
                let both = vec![alone, Pane { tab: id, ..alone }];
                if let Some(mut split) = Split::new(edge.axis(), both) {
                    split.remove(id);
                    split.insert(id, target, edge);
                    space.splits.push(split);
                }
            }
        }
        self.activate(id)
    }

    /// Saca una terminal de su división y se queda con ella a la vista.
    pub fn separate(&mut self, id: TabId) {
        self.space_mut().detach(id);
        self.activate(id);
    }

    /// Cambia la división actual, si hay.
    pub fn change_split(&mut self, change: impl FnOnce(&mut Split)) {
        let space = self.space_mut();
        if let Some(split) = space.active.and_then(|id| space.split_of_mut(id)) {
            change(split);
        }
    }

    /// Pasa el teclado al panel de al lado, dando la vuelta en los extremos.
    pub fn cycle_pane(&mut self, forward: bool) {
        let panes = self.visible();
        let position = panes
            .iter()
            .position(|id| Some(*id) == self.space().active());
        if let Some(position) = position {
            let step = if forward { 1 } else { panes.len() - 1 };
            self.activate(panes[(position + step) % panes.len()]);
        }
    }

    /// Rehace una división guardada, con las posiciones de sus filas.
    pub fn restore_split(&mut self, space: usize, mut split: Split, positions: &[usize]) {
        let Some(space) = self.spaces.get_mut(space) else {
            return;
        };
        let ids: Vec<TabId> = positions
            .iter()
            .filter_map(|position| Some(space.tabs().nth(*position)?.id))
            .collect();
        let repeated = |(index, id): (usize, &TabId)| ids[..index].contains(id);
        let valid = ids.len() == split.panes().len()
            && !ids.iter().enumerate().any(repeated)
            && ids.iter().all(|id| space.split_of(*id).is_none());
        if valid && split.assign(&ids) {
            space.splits.push(split);
        }
    }

    /// Espacio en el que está una fila.
    pub fn space_of(&self, id: TabId) -> Option<usize> {
        self.spaces
            .iter()
            .position(|space| space.locate(id).is_some())
    }

    pub fn section_of(&self, id: TabId) -> Option<Section> {
        Some(self.space().locate(id)?.0)
    }

    pub fn rename_tab(&mut self, id: TabId, name: &str) {
        let space = self.space_mut();
        let Some((section, index)) = space.locate(id) else {
            return;
        };
        // Una sesión sin nombre vuelve al automático; un pin conserva el que tenía.
        if section == Section::Sessions || !name.trim().is_empty() {
            space.section_mut(section)[index].name = name.trim().to_owned();
        }
    }

    pub fn set_tab_icon(&mut self, id: TabId, icon: Option<String>) {
        let space = self.space_mut();
        if let Some((section, index)) = space.locate(id) {
            space.section_mut(section)[index].icon = icon;
        }
    }

    pub fn set_space_icon(&mut self, icon: Option<String>) {
        self.space_mut().icon = icon;
    }

    /// Pasa al Espacio de al lado sin dar la vuelta: con un gesto, saltar del último al primero
    /// desorienta.
    pub fn step_space(&mut self, step: Step) {
        self.current = match step {
            Step::Next => (self.current + 1).min(self.spaces.len() - 1),
            Step::Previous => self.current.saturating_sub(1),
        };
    }

    pub fn select_space(&mut self, index: usize) {
        if index < self.spaces.len() {
            self.current = index;
        }
    }

    /// Avanza o retrocede de Espacio, dando la vuelta en los extremos.
    pub fn cycle_space(&mut self, forward: bool) {
        let len = self.spaces.len();
        self.current = (self.current + if forward { 1 } else { len - 1 }) % len;
    }

    pub fn add_space(&mut self) {
        let color = self
            .spaces
            .last()
            .map_or_else(SpaceColor::default, |space| space.color.next());
        self.spaces.push(Space::new("Nuevo espacio", color));
        self.current = self.spaces.len() - 1;
    }

    pub fn rename_space(&mut self, name: &str) {
        if !name.trim().is_empty() {
            self.space_mut().name = name.trim().to_owned();
        }
    }

    pub fn recolor_space(&mut self) {
        let space = self.space_mut();
        space.color = space.color.next();
    }

    /// Solo elimina un Espacio vacío, y nunca el último.
    pub fn remove_space(&mut self) -> bool {
        if self.spaces.len() == 1 || self.space().tabs().next().is_some() {
            return false;
        }
        self.spaces.remove(self.current);
        self.current = self.current.min(self.spaces.len() - 1);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(tabs: &[Tab]) -> Vec<TabId> {
        tabs.iter().map(|tab| tab.id).collect()
    }

    /// Un Espacio con dos pines (0 y 1, apagados) y dos sesiones (2 y 3, activa la 3).
    fn workspace() -> Workspace {
        let mut space = Space::new("A", SpaceColor::Blue);
        for name in ["p0", "p1"] {
            space.pins.push(Tab {
                name: name.into(),
                ..Default::default()
            });
        }
        let mut workspace = Workspace::new(vec![space, Space::new("B", SpaceColor::Red)], 0, true);
        assert_eq!(workspace.open(None), 2);
        assert_eq!(workspace.open(None), 3);
        workspace
    }

    #[test]
    fn closing_selects_the_nearest_live_tab() {
        let mut workspace = workspace();
        workspace.close(3);
        assert_eq!(workspace.space().active(), Some(2));
        workspace.close(2);
        assert_eq!(workspace.space().active(), None);
        assert!(!workspace.has_open());
        assert!(workspace.space().sessions.is_empty());
    }

    #[test]
    fn closing_falls_back_to_a_restored_session_but_not_to_a_pin() {
        let mut workspace = workspace();
        workspace.space_mut().sessions[0].live = false;
        workspace.close(3);
        assert_eq!(workspace.space().active(), Some(2));
        workspace.close(2);
        assert_eq!(workspace.space().active(), None);
    }

    #[test]
    fn closing_a_pin_turns_it_off_but_keeps_it() {
        let mut workspace = workspace();
        assert!(workspace.activate(0));
        assert!(workspace.tab(0).unwrap().live);
        workspace.close(0);
        assert_eq!(ids(&workspace.space().pins), [0, 1]);
        assert!(!workspace.tab(0).unwrap().live);
        // El pin 1 está apagado: la vecina viva es la sesión 2.
        assert_eq!(workspace.space().active(), Some(2));
    }

    #[test]
    fn closing_an_inactive_tab_keeps_the_active_one() {
        let mut workspace = workspace();
        workspace.close(2);
        assert_eq!(workspace.space().active(), Some(3));
    }

    #[test]
    fn closing_works_from_another_space() {
        let mut workspace = workspace();
        workspace.select_space(1);
        workspace.close(3);
        assert_eq!(ids(&workspace.spaces()[0].sessions), [2]);
        assert_eq!(workspace.spaces()[0].active(), Some(2));
        assert_eq!(workspace.current(), 1);
    }

    #[test]
    fn pinning_keeps_the_visible_name_and_directory() {
        let mut workspace = workspace();
        workspace.pin(3, "api".into(), Some("/srv".into()));
        assert_eq!(ids(&workspace.space().pins), [0, 1, 3]);
        let tab = workspace.tab(3).unwrap();
        assert_eq!(
            (tab.name.as_str(), tab.cwd.clone()),
            ("api", Some("/srv".into()))
        );
        assert_eq!(workspace.space().active(), Some(3));

        workspace.unpin(3);
        assert_eq!(ids(&workspace.space().sessions), [3, 2]);
        workspace.unpin(0);
        assert_eq!(workspace.tab(0), None, "un pin apagado desaparece");
    }

    #[test]
    fn reordering_stays_inside_the_section() {
        let mut workspace = workspace();
        workspace.reorder(3, Some(2));
        assert_eq!(ids(&workspace.space().sessions), [3, 2]);
        workspace.reorder(3, None);
        assert_eq!(ids(&workspace.space().sessions), [2, 3]);
        workspace.reorder(2, Some(2));
        assert_eq!(ids(&workspace.space().sessions), [2, 3]);
        workspace.reorder(99, None);
    }

    #[test]
    fn blank_names_never_leave_something_unnamed() {
        let mut workspace = workspace();
        workspace.rename_tab(0, "  ");
        assert_eq!(workspace.tab(0).unwrap().name, "p0");
        workspace.rename_tab(2, " web ");
        assert_eq!(workspace.tab(2).unwrap().name, "web");
        workspace.rename_tab(2, "");
        assert_eq!(workspace.tab(2).unwrap().name, "");
        workspace.rename_space("");
        assert_eq!(workspace.space().name, "A");
    }

    #[test]
    fn only_empty_spaces_can_be_removed_and_never_the_last() {
        let mut workspace = workspace();
        assert!(!workspace.remove_space());
        workspace.cycle_space(true);
        assert!(workspace.remove_space());
        assert_eq!(workspace.current(), 0);
        for id in [2, 3] {
            workspace.close(id);
        }
        for id in [0, 1] {
            workspace.unpin(id);
        }
        assert!(!workspace.remove_space());
    }

    #[test]
    fn icons_survive_pinning() {
        let mut workspace = workspace();
        workspace.set_tab_icon(3, Some("rocket".into()));
        workspace.pin(3, "api".into(), None);
        assert_eq!(workspace.tab(3).unwrap().icon.as_deref(), Some("rocket"));
        workspace.unpin(3);
        assert_eq!(workspace.tab(3).unwrap().icon.as_deref(), Some("rocket"));
    }

    #[test]
    fn stepping_stops_at_the_ends() {
        let mut workspace = workspace();
        workspace.step_space(Step::Previous);
        assert_eq!(workspace.current(), 0);
        workspace.step_space(Step::Next);
        workspace.step_space(Step::Next);
        assert_eq!(workspace.current(), 1);
    }

    #[test]
    fn spaces_cycle_in_both_directions() {
        let mut workspace = workspace();
        workspace.cycle_space(false);
        assert_eq!(workspace.current(), 1);
        workspace.cycle_space(true);
        assert_eq!(workspace.current(), 0);
        workspace.select_space(9);
        assert_eq!(workspace.current(), 0);
        workspace.add_space();
        assert_eq!(workspace.current(), 2);
        assert_eq!(workspace.space().color, SpaceColor::Purple);
    }

    fn row_ids(workspace: &Workspace) -> Vec<Vec<TabId>> {
        let rows = workspace.space().rows();
        rows.iter()
            .map(|row| row.tabs.iter().map(|tab| tab.id).collect())
            .collect()
    }

    #[test]
    fn joining_groups_rows_where_the_first_one_is() {
        let mut workspace = workspace();
        assert!(workspace.join(3, 0, Edge::Left));
        assert_eq!(workspace.visible(), [3, 0]);
        assert_eq!(workspace.space().active(), Some(3));
        assert!(workspace.tab(0).unwrap().live, "se enciende al verse");
        assert_eq!(row_ids(&workspace), [vec![3, 0], vec![1], vec![2]]);
        assert_eq!(workspace.space().rows()[0].leader, 0);
        // Cada una sigue en su sección.
        assert_eq!(workspace.section_of(3), Some(Section::Sessions));

        assert!(!workspace.join(3, 3, Edge::Left));
        assert!(!workspace.join(99, 0, Edge::Left));
    }

    #[test]
    fn a_split_has_room_for_four() {
        let mut workspace = workspace();
        let extra = [workspace.open(None), workspace.open(None)];
        for id in [2, 3, extra[0]] {
            assert!(workspace.join(id, 0, Edge::Right));
        }
        assert_eq!(workspace.visible(), [0, extra[0], 3, 2]);
        assert!(!workspace.can_join(extra[1], 0));
        // Dentro del grupo se puede seguir recolocando.
        assert!(workspace.join(2, 0, Edge::Left));
        assert_eq!(workspace.visible(), [2, 0, extra[0], 3]);
    }

    #[test]
    fn two_panes_can_change_direction() {
        let mut workspace = workspace();
        workspace.join(3, 2, Edge::Right);
        assert!(workspace.join(3, 2, Edge::Top));
        assert_eq!(workspace.visible(), [3, 2]);
        assert_eq!(workspace.space().splits().len(), 1);
        assert_eq!(workspace.space().splits()[0].axis, Edge::Top.axis());
    }

    #[test]
    fn closing_and_separating_panes() {
        let mut workspace = workspace();
        workspace.join(3, 2, Edge::Right);
        workspace.join(1, 3, Edge::Right);
        assert_eq!(workspace.visible(), [2, 3, 1]);
        workspace.close(3);
        // El pin 1 sigue ahí; el teclado pasa al panel siguiente.
        assert_eq!(workspace.visible(), [2, 1]);
        workspace.activate(1);
        workspace.close(1);
        assert_eq!(workspace.space().active(), Some(2));
        assert!(workspace.space().splits().is_empty());

        workspace.join(0, 2, Edge::Left);
        workspace.separate(2);
        assert_eq!(workspace.visible(), [2]);
        assert_eq!(row_ids(&workspace), [vec![0], vec![1], vec![2]]);
    }

    #[test]
    fn moving_to_another_split_leaves_the_first() {
        let mut workspace = workspace();
        workspace.join(3, 2, Edge::Right);
        workspace.join(1, 0, Edge::Right);
        workspace.join(3, 0, Edge::Right);
        assert_eq!(workspace.visible(), [0, 3, 1]);
        assert_eq!(workspace.space().splits().len(), 1);
    }

    #[test]
    fn the_keyboard_cycles_through_the_panes() {
        let mut workspace = workspace();
        workspace.join(3, 2, Edge::Right);
        workspace.cycle_pane(true);
        assert_eq!(workspace.space().active(), Some(2));
        workspace.cycle_pane(false);
        assert_eq!(workspace.space().active(), Some(3));
        assert_eq!(workspace.space().splits()[0].focused, 3);
        workspace.separate(3);
        workspace.cycle_pane(true);
        assert_eq!(workspace.space().active(), Some(3));
    }
}
