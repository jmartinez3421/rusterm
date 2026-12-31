//! Modelo de Espacios, pines y sesiones. Puro: no conoce ventanas ni procesos.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::swipe::Step;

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

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Space {
    pub name: String,
    pub color: SpaceColor,
    pub icon: Option<String>,
    pub pins: Vec<Tab>,
    pub sessions: Vec<Tab>,
    active: Option<TabId>,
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

    /// Activa una fila del Espacio actual; un pin apagado pasa a estar vivo.
    pub fn activate(&mut self, id: TabId) -> bool {
        let space = self.space_mut();
        let Some((section, index)) = space.locate(id) else {
            return false;
        };
        space.section_mut(section)[index].live = true;
        space.active = Some(id);
        true
    }

    /// Cierra una terminal de cualquier Espacio. Los pines se apagan; las sesiones desaparecen.
    pub fn close(&mut self, id: TabId) {
        for space in &mut self.spaces {
            let Some((section, index)) = space.locate(id) else {
                continue;
            };
            let next = space.neighbour(id);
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
        self.space().active().into_iter().collect()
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
}
