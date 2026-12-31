//! Pintado de la barra lateral.

use std::time::Duration;

use gpui::{
    Animation, AnimationExt, AnyElement, App, AppContext, Context, ElementId, InteractiveElement,
    IntoElement, MouseButton, ParentElement, Pixels, Render, SharedString,
    StatefulInteractiveElement, Styled, Window, div, px,
};

use super::{
    icon,
    swipe::Step,
    workspace::{Row, Section, Space, SpaceColor, Tab, TabId},
};
use crate::{
    main_view::{EditTarget, MainView, Status},
    theme,
};

pub const SIDEBAR_WIDTH: Pixels = px(220.);

/// Fila que se está arrastrando. También es lo que se pinta bajo el puntero.
#[derive(Clone)]
pub struct DraggedTab {
    pub id: TabId,
    pub label: SharedString,
}

impl Render for DraggedTab {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px(px(10.))
            .py(px(5.))
            .max_w(SIDEBAR_WIDTH)
            .truncate()
            .rounded(px(6.))
            .bg(theme::hsla(theme::active()))
            .text_size(px(12.5))
            .text_color(theme::hsla(theme::FOREGROUND))
            .child(self.label.clone())
    }
}

pub fn space_color(color: SpaceColor) -> gpui::Hsla {
    let index = match color {
        SpaceColor::Red => 1,
        SpaceColor::Green => 2,
        SpaceColor::Yellow => 3,
        SpaceColor::Blue => 4,
        SpaceColor::Purple => 5,
        SpaceColor::Cyan => 6,
    };
    theme::hsla(theme::palette(index))
}

/// Icono del Espacio o, si no tiene, un punto de su color.
pub fn space_mark(space: &Space, size: Pixels, opacity: f32) -> AnyElement {
    let color = space_color(space.color).opacity(opacity);
    icon::render(space.icon.as_deref(), size, color).unwrap_or_else(|| {
        div()
            .size(px(8.))
            .flex_none()
            .rounded_full()
            .bg(color)
            .into_any_element()
    })
}

/// Anillo mientras trabaja; punto verde o rojo cuando ha terminado sin verse.
fn status_mark(status: Status, space: &Space) -> Option<gpui::Div> {
    let mark = div().size(px(8.)).flex_none().rounded_full();
    match status {
        Status::Idle => None,
        Status::Running => Some(
            mark.border(px(1.5))
                .border_color(space_color(space.color).opacity(0.8)),
        ),
        Status::Done => Some(mark.bg(theme::hsla(theme::palette(2)))),
        Status::Failed => Some(mark.bg(theme::hsla(theme::ERROR))),
    }
}

fn row_id(name: &'static str, id: TabId) -> ElementId {
    (name, id as usize).into()
}

impl MainView {
    pub fn render_sidebar(&self, cx: &Context<Self>) -> AnyElement {
        let space = self.workspace().space();
        let title = match self.editor_for(EditTarget::Space) {
            Some(editor) => editor.into_any_element(),
            None => div()
                .truncate()
                .child(space.name.clone())
                .into_any_element(),
        };
        let header = div()
            .id("space-name")
            .flex()
            .flex_none()
            .items_center()
            .gap(px(8.))
            .h(px(28.))
            .px(px(10.))
            .text_color(theme::hsla(theme::FOREGROUND))
            .child(
                div()
                    .id("space-icon")
                    .size(px(16.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(4.))
                    .hover(|style| style.bg(theme::hsla(theme::hover())))
                    .child(space_mark(space, px(14.), 1.))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(|view, _, window, cx| {
                        cx.stop_propagation();
                        view.pick_icon(EditTarget::Space, window, cx);
                    })),
            )
            .child(title)
            .on_click(cx.listener(|view, event: &gpui::ClickEvent, window, cx| {
                if event.click_count() == 2 {
                    view.edit(EditTarget::Space, window, cx);
                }
            }));

        let (pins, sessions): (Vec<_>, Vec<_>) = space
            .rows()
            .into_iter()
            .partition(|row| row.section == Section::Pins);
        let pins = pins.iter().map(|row| self.render_row(row, cx));
        let sessions = sessions.iter().map(|row| self.render_row(row, cx));
        let divider = div()
            .mx(px(10.))
            .my(px(6.))
            .h(px(1.))
            .bg(theme::hsla(theme::active()));

        let content = div()
            .relative()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(header)
            .child(
                div()
                    .id("tabs")
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .overflow_y_scroll()
                    .px(px(6.))
                    .child(
                        drop_zone(Section::Pins, cx)
                            .min_h(px(8.))
                            .pt(px(4.))
                            .children(pins),
                    )
                    .child(divider)
                    .child(
                        drop_zone(Section::Sessions, cx)
                            .flex_1()
                            .min_h(px(30.))
                            .children(sessions)
                            .child(new_terminal_row(cx)),
                    ),
            );
        let content = match self.slide() {
            None => content.into_any_element(),
            // El contenido entra desde el lado hacia el que se ha ido.
            Some((step, count)) => {
                let side = if step == Step::Next { 1. } else { -1. };
                let animation =
                    Animation::new(Duration::from_millis(160)).with_easing(gpui::ease_out_quint());
                content
                    .with_animation(("space", count), animation, move |content, progress| {
                        content
                            .left(px(40. * side * (1. - progress)))
                            .opacity(progress)
                    })
                    .into_any_element()
            }
        };

        div()
            .w(SIDEBAR_WIDTH)
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .pt(px(40.))
            .bg(theme::hsla(theme::sidebar()))
            .text_size(px(12.5))
            .overflow_hidden()
            .child(content)
            .children(self.icon_picker())
            .child(self.render_spaces(cx))
            .into_any_element()
    }

    fn render_row(&self, row: &Row, cx: &Context<Self>) -> AnyElement {
        match &row.tabs[..] {
            [tab] => self.render_tab(tab, row.section == Section::Pins, cx),
            _ => self.render_group(row, cx),
        }
    }

    /// División: una fila con una ficha por panel, en el mismo orden.
    fn render_group(&self, row: &Row, cx: &Context<Self>) -> AnyElement {
        let active = self.workspace().space().active();
        let shown = row.tabs.iter().any(|tab| Some(tab.id) == active);
        let (section, leader) = (row.section, row.leader);
        let chips = row.tabs.iter().map(|tab| {
            let id = tab.id;
            let chip = div()
                .id(row_id("tab", id))
                .flex_1()
                .min_w_0()
                .h_full()
                .flex()
                .items_center()
                .gap(px(5.))
                .px(px(7.))
                .rounded(px(5.))
                .text_color(theme::hsla(if tab.live {
                    theme::FOREGROUND
                } else {
                    theme::MUTED
                }));
            let chip = if active == Some(id) {
                chip.bg(theme::hsla(theme::pressed()))
            } else {
                chip.hover(|style| style.bg(theme::hsla(theme::hover())))
            };
            if let Some(editor) = self.editor_for(EditTarget::Tab(id)) {
                return chip.child(editor).into_any_element();
            }
            let label = self.label(id, cx);
            // Con tres o más no caben los nombres: solo el de la activa.
            let named = row.tabs.len() == 2 || active == Some(id);
            let text = named.then(|| div().flex_1().min_w_0().truncate().child(label.clone()));
            let chip = chip
                .children(self.tab_icon(id, px(14.), cx))
                .children(text)
                .children(status_mark(self.status(id), self.workspace().space()));
            let chip = if named { chip } else { chip.justify_center() };
            with_tab_events(chip, DraggedTab { id, label }, section, leader, cx).into_any_element()
        });
        div()
            .h(px(32.))
            .flex_none()
            .flex()
            .gap(px(2.))
            .p(px(2.))
            .rounded(px(7.))
            .bg(theme::hsla(if shown {
                theme::active()
            } else {
                theme::hover()
            }))
            .children(chips)
            .into_any_element()
    }

    /// Icono de una terminal, teñido con el color del Espacio si es propio. Si no, el de su proyecto.
    pub fn tab_icon(&self, id: TabId, size: Pixels, cx: &App) -> Option<AnyElement> {
        let tab = self.workspace().tab(id)?;
        let project = self.project_icon(id, cx);
        let muted = theme::hsla(theme::MUTED);
        let (icon, tint) = match (tab.icon.as_deref(), project) {
            (Some(own), _) => (own, space_color(self.workspace().space().color)),
            (None, Some(project)) => (project, theme::hsla(theme::FOREGROUND).opacity(0.8)),
            (None, None) => ("terminal", muted),
        };
        let tint = if tab.live { tint } else { muted };
        icon::render(Some(icon), size, tint).or_else(|| icon::render(Some("terminal"), size, muted))
    }

    fn render_tab(&self, tab: &Tab, pinned: bool, cx: &Context<Self>) -> AnyElement {
        let id = tab.id;
        let active = self.workspace().space().active() == Some(id);
        let label = self.label(id, cx);
        let color = if tab.live {
            theme::FOREGROUND
        } else {
            theme::MUTED
        };

        let row = div()
            .id(row_id("tab", id))
            .group("tab")
            .relative()
            .h(px(30.))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(6.))
            .px(px(10.))
            .rounded(px(6.))
            .text_color(theme::hsla(color));
        let row = if active {
            row.bg(theme::hsla(theme::active()))
        } else {
            row.hover(|style| style.bg(theme::hsla(theme::hover())))
        };
        if let Some(editor) = self.editor_for(EditTarget::Tab(id)) {
            return row.child(editor).into_any_element();
        }

        let button = |name: &'static str, glyph: &'static str| {
            div()
                .id(row_id(name, id))
                .invisible()
                .group_hover("tab", |style| style.visible())
                .flex_none()
                .w(px(16.))
                .text_center()
                .text_color(theme::hsla(theme::MUTED))
                .hover(|style| style.text_color(theme::hsla(theme::FOREGROUND)))
                // Pulsar un botón no activa ni arrastra la fila.
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(glyph)
        };
        let pin = button("pin", if pinned { "◆" } else { "◇" }).on_click(cx.listener(
            move |view, _, window, cx| {
                cx.stop_propagation();
                view.toggle_pin(id, window, cx);
            },
        ));
        let close = tab.live.then(|| {
            button("close", "×").on_click(cx.listener(move |view, _, window, cx| {
                cx.stop_propagation();
                view.request_close_tab(id, window, cx);
            }))
        });
        let icon = div()
            .id(row_id("icon", id))
            .size(px(16.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .children(self.tab_icon(id, px(14.), cx))
            // En una fila sin activar, el clic la activa como en el resto de la fila.
            .on_click(cx.listener(move |view, _, window, cx| {
                if active {
                    cx.stop_propagation();
                    view.pick_icon(EditTarget::Tab(id), window, cx);
                }
            }));
        let status = status_mark(self.status(id), self.workspace().space());
        let dragged = DraggedTab {
            id,
            label: label.clone(),
        };
        let section = if pinned {
            Section::Pins
        } else {
            Section::Sessions
        };
        let row = row
            .child(icon)
            .child(div().flex_1().min_w_0().truncate().child(label))
            // Ocupa el sitio de los botones, que lo sustituyen al pasar el ratón.
            .children(status.map(|mark| {
                div()
                    .absolute()
                    .right(px(13.))
                    .group_hover("tab", |style| style.invisible())
                    .child(mark)
            }))
            .child(pin)
            .children(close);
        with_tab_events(row, dragged, section, id, cx).into_any_element()
    }

    fn render_spaces(&self, cx: &Context<Self>) -> impl IntoElement {
        let current = self.workspace().current();
        let dots = self
            .workspace()
            .spaces()
            .iter()
            .enumerate()
            .map(|(index, space)| {
                let opacity = if index == current { 1. } else { 0.4 };
                div()
                    .id(("space", index))
                    .size(px(22.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(6.))
                    .hover(|style| style.bg(theme::hsla(theme::hover())))
                    .relative()
                    .child(space_mark(space, px(14.), opacity))
                    .children(
                        // Lo del Espacio actual ya se ve en sus filas.
                        status_mark(self.space_status(space), space)
                            .filter(|_| index != current)
                            .map(|mark| mark.size(px(6.)).absolute().top(px(2.)).right(px(2.))),
                    )
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.switch_space(window, cx, move |workspace| {
                            workspace.select_space(index)
                        });
                    }))
            });
        div()
            .flex()
            .flex_none()
            .flex_wrap()
            .justify_center()
            .py(px(8.))
            .children(dots)
    }
}

/// Clic, doble clic y arrastre, iguales en una fila y en una ficha. Lo que se suelta encima se
/// coloca delante de `leader`.
fn with_tab_events(
    element: gpui::Stateful<gpui::Div>,
    dragged: DraggedTab,
    section: Section,
    leader: TabId,
    cx: &Context<MainView>,
) -> gpui::Stateful<gpui::Div> {
    let id = dragged.id;
    element
        .on_click(
            cx.listener(move |view, event: &gpui::ClickEvent, window, cx| {
                if event.click_count() == 2 {
                    view.edit(EditTarget::Tab(id), window, cx);
                } else {
                    view.activate_tab(id, window, cx);
                }
            }),
        )
        .on_drag(dragged, |dragged, _, _, cx| cx.new(|_| dragged.clone()))
        .drag_over::<DraggedTab>(|style, _, _, _| style.bg(theme::hsla(theme::SELECTION)))
        .on_drop(cx.listener(move |view, dragged: &DraggedTab, window, cx| {
            cx.stop_propagation();
            // Soltar una terminal sobre sí misma no es moverla.
            if dragged.id != id {
                view.move_tab(dragged.id, section, Some(leader), window, cx);
            }
        }))
}

fn drop_zone(section: Section, cx: &Context<MainView>) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .flex_none()
        .gap(px(2.))
        .on_drop(cx.listener(move |view, dragged: &DraggedTab, window, cx| {
            view.move_tab(dragged.id, section, None, window, cx);
        }))
}

fn new_terminal_row(cx: &Context<MainView>) -> impl IntoElement {
    div()
        .id("new-terminal")
        .h(px(30.))
        .flex_none()
        .flex()
        .items_center()
        .px(px(10.))
        .rounded(px(6.))
        .text_color(theme::hsla(theme::MUTED))
        .hover(|style| style.bg(theme::hsla(theme::hover())))
        .child("+ Nueva terminal")
        .on_click(cx.listener(|view, _, window, cx| view.new_terminal(window, cx)))
}
