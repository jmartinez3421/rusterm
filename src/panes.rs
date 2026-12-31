//! Contenido de la ventana: una terminal o varias a la vez, y dónde soltar otra.

use gpui::{
    AnyElement, AppContext, Bounds, Context, CursorStyle, DragMoveEvent, InteractiveElement,
    IntoElement, MouseButton, MouseDownEvent, ParentElement, Pixels, Point,
    StatefulInteractiveElement, Styled, canvas, div, px, relative,
};

use crate::{
    main_view::{EditTarget, MainView},
    sidebar::{
        DraggedTab, icon, space_color,
        split::{Axis, Edge},
        workspace::TabId,
    },
    theme,
};

/// Separación entre paneles, que es también lo que se agarra para redimensionarlos.
const GAP: Pixels = px(6.);

impl MainView {
    pub fn render_content(&self, cx: &Context<Self>) -> AnyElement {
        let space = self.workspace().space();
        let Some(active) = space.active() else {
            return div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(13.))
                .text_color(theme::hsla(theme::MUTED))
                .child("⌘T abre una terminal")
                .on_drop(cx.listener(|view, dragged: &DraggedTab, window, cx| {
                    view.activate_tab(dragged.id, window, cx);
                }))
                .into_any_element();
        };
        let Some(split) = space.split_of(active) else {
            return div()
                .flex_1()
                .min_h_0()
                .flex()
                .child(
                    self.render_pane(active, 1., cx)
                        .children(self.terminal(active)),
                )
                .into_any_element();
        };

        let view = cx.entity();
        let measure = canvas(
            move |bounds, _, cx| view.update(cx, |view, _| view.set_content_bounds(bounds)),
            |_, _, _, _| (),
        );
        let mut content = div()
            .relative()
            .flex_1()
            .min_h_0()
            .mx(GAP)
            .mb(GAP)
            .flex()
            .child(measure.absolute().size_full());
        if split.axis == Axis::Column {
            content = content.flex_col();
        }
        for (index, pane) in split.panes().iter().enumerate() {
            if index > 0 {
                content = content.child(self.render_divider(index - 1, split.axis, cx));
            }
            let border = if pane.tab == active {
                space_color(space.color).opacity(0.55)
            } else {
                theme::hsla(theme::active())
            };
            content = content.child(
                self.render_pane(pane.tab, pane.weight, cx)
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(border)
                    .child(self.render_pane_header(pane.tab, pane.tab == active, cx))
                    .child(div().flex_1().min_h_0().children(self.terminal(pane.tab))),
            );
        }
        content.into_any_element()
    }

    /// Hueco de un panel, que admite soltar otra terminal en cualquiera de sus lados.
    fn render_pane(&self, id: TabId, weight: f32, cx: &Context<Self>) -> gpui::Div {
        let preview = self
            .drop_target()
            .filter(|(target, _)| *target == id && cx.has_active_drag())
            .map(|(_, edge)| {
                let area = div()
                    .absolute()
                    .rounded(px(8.))
                    .bg(theme::hsla(theme::SELECTION).opacity(0.55));
                match edge {
                    Edge::Left => area.left_0().top_0().h_full().w(relative(0.5)),
                    Edge::Right => area.right_0().top_0().h_full().w(relative(0.5)),
                    Edge::Top => area.left_0().top_0().w_full().h(relative(0.5)),
                    Edge::Bottom => area.left_0().bottom_0().w_full().h(relative(0.5)),
                }
            });
        // La vista previa va la última para quedar encima de la terminal.
        let preview = gpui::deferred(div().absolute().size_full().children(preview));
        div()
            .relative()
            .flex_grow(weight)
            .flex_basis(px(0.))
            .min_w_0()
            .min_h_0()
            .on_drag_move(
                cx.listener(move |view, event: &DragMoveEvent<DraggedTab>, _, cx| {
                    let dragged = event.drag(cx).id;
                    view.drag_over_pane(dragged, id, event.event.position, event.bounds, cx);
                }),
            )
            .on_drop(cx.listener(move |view, dragged: &DraggedTab, window, cx| {
                view.drop_on_pane(dragged.id, window, cx);
            }))
            .child(preview)
    }

    /// Cabecera de un panel: dice cuál es y sirve para llevarlo a otro sitio.
    fn render_pane_header(&self, id: TabId, active: bool, cx: &Context<Self>) -> impl IntoElement {
        let label = self.label(id, cx);
        let button = |name: &'static str, icon: &'static str| {
            div()
                .id((name, id as usize))
                .invisible()
                .group_hover("pane-header", |style| style.visible())
                .flex_none()
                .size(px(18.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(4.))
                .hover(|style| style.bg(theme::hsla(theme::active())))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(icon::control(icon, px(12.), theme::hsla(theme::MUTED)))
        };
        let dragged = DraggedTab {
            id,
            label: label.clone(),
        };
        div()
            .id(("pane-header", id as usize))
            .group("pane-header")
            .flex_none()
            .h(px(26.))
            .flex()
            .items_center()
            .gap(px(6.))
            .pl(px(10.))
            .pr(px(5.))
            .text_size(px(11.5))
            .text_color(theme::hsla(if active {
                theme::FOREGROUND
            } else {
                theme::MUTED
            }))
            .cursor(CursorStyle::OpenHand)
            .children(self.tab_icon(id, px(12.), cx))
            .child(div().flex_1().min_w_0().truncate().child(label))
            .child(
                button("separate", "square-arrow-out-up-right").on_click(cx.listener(
                    move |view, _, window, cx| {
                        cx.stop_propagation();
                        view.change_workspace(window, cx, |workspace| workspace.separate(id));
                    },
                )),
            )
            .child(
                button("close-pane", "x").on_click(cx.listener(move |view, _, window, cx| {
                    cx.stop_propagation();
                    view.request_close_tab(id, window, cx);
                })),
            )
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
    }

    fn render_divider(&self, index: usize, axis: Axis, cx: &Context<Self>) -> impl IntoElement {
        let divider = div().id(("divider", index)).flex_none();
        let divider = match axis {
            Axis::Row => divider.w(GAP).h_full().cursor(CursorStyle::ResizeColumn),
            Axis::Column => divider.h(GAP).w_full().cursor(CursorStyle::ResizeRow),
        };
        divider.on_mouse_down(
            MouseButton::Left,
            cx.listener(move |view, event: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                view.grab_divider(index, event.click_count, cx);
            }),
        )
    }
}

/// Lado del panel más cercano al puntero.
pub fn edge_at(position: Point<Pixels>, bounds: Bounds<Pixels>, axis: Option<Axis>) -> Edge {
    Edge::nearest(
        (position.x - bounds.left()) / bounds.size.width,
        (position.y - bounds.top()) / bounds.size.height,
        axis,
    )
}
