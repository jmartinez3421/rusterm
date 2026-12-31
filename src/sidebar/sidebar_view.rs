//! Pintado de la barra lateral.

use gpui::{
    AnyElement, AppContext, Context, ElementId, InteractiveElement, IntoElement, MouseButton,
    ParentElement, Pixels, Render, SharedString, StatefulInteractiveElement, Styled, Window, div,
    px,
};

use super::workspace::{Section, SpaceColor, Tab, TabId};
use crate::{
    main_view::{EditTarget, MainView},
    theme,
};

pub const SIDEBAR_WIDTH: Pixels = px(220.);

/// Fila que se está arrastrando. También es lo que se pinta bajo el puntero.
#[derive(Clone)]
struct DraggedTab {
    id: TabId,
    label: SharedString,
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

fn space_color(color: SpaceColor) -> gpui::Hsla {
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
                    .size(px(8.))
                    .flex_none()
                    .rounded_full()
                    .bg(space_color(space.color)),
            )
            .child(title)
            .on_click(cx.listener(|view, event: &gpui::ClickEvent, window, cx| {
                if event.click_count() == 2 {
                    view.edit(EditTarget::Space, window, cx);
                }
            }));

        let pins = space.pins.iter().map(|tab| self.render_row(tab, true, cx));
        let sessions = space
            .sessions
            .iter()
            .map(|tab| self.render_row(tab, false, cx));
        let divider = div()
            .mx(px(10.))
            .my(px(6.))
            .h(px(1.))
            .bg(theme::hsla(theme::active()));

        div()
            .w(SIDEBAR_WIDTH)
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .pt(px(40.))
            .bg(theme::hsla(theme::sidebar()))
            .text_size(px(12.5))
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
            )
            .child(self.render_spaces(cx))
            .into_any_element()
    }

    fn render_row(&self, tab: &Tab, pinned: bool, cx: &Context<Self>) -> AnyElement {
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
                view.close_tab(id, window, cx);
            }))
        });
        let dragged = DraggedTab {
            id,
            label: label.clone(),
        };
        row.child(div().flex_1().min_w_0().truncate().child(label))
            .child(pin)
            .children(close)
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
                let section = if pinned {
                    Section::Pins
                } else {
                    Section::Sessions
                };
                view.move_tab(dragged.id, section, Some(id), window, cx);
            }))
            .into_any_element()
    }

    fn render_spaces(&self, cx: &Context<Self>) -> impl IntoElement {
        let current = self.workspace().current();
        let dots = self
            .workspace()
            .spaces()
            .iter()
            .enumerate()
            .map(|(index, space)| {
                let color = space_color(space.color);
                let dot = div().size(px(8.)).rounded_full();
                let dot = if index == current {
                    dot.bg(color)
                } else {
                    dot.bg(color.opacity(0.35))
                };
                div()
                    .id(("space", index))
                    .size(px(22.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(6.))
                    .hover(|style| style.bg(theme::hsla(theme::hover())))
                    .child(dot)
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.change_workspace(window, cx, move |workspace| {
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
