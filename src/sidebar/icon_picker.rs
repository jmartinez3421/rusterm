//! Selector de iconos, dentro de la barra lateral.

use std::ops::Range;

use gpui::{
    Bounds, Context, ElementInputHandler, EntityInputHandler, EventEmitter, FocusHandle,
    InteractiveElement, IntoElement, KeyDownEvent, ParentElement, Pixels, Point, Render,
    SharedString, StatefulInteractiveElement, Styled, Subscription, UTF16Selection, Window, canvas,
    div, px,
};

use super::icon;
use crate::theme;

pub enum PickerEvent {
    /// `None` quita el icono.
    Pick(Option<String>),
    Close,
}

pub struct IconPicker {
    focus: FocusHandle,
    title: SharedString,
    current: Option<String>,
    _blur: Subscription,
}

impl EventEmitter<PickerEvent> for IconPicker {}

impl IconPicker {
    pub fn new(
        title: SharedString,
        current: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let blur = cx.on_blur(&focus, window, |_, window, cx| {
            // El panel de emojis del sistema le quita la ventana activa: eso no es cerrar.
            if window.is_window_active() {
                cx.emit(PickerEvent::Close);
            }
        });
        Self {
            focus,
            title,
            current,
            _blur: blur,
        }
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.key == "escape" {
            cx.emit(PickerEvent::Close);
            cx.stop_propagation();
        }
    }
}

/// Recibe el emoji que inserta el panel del sistema.
impl EntityInputHandler for IconPicker {
    fn text_for_range(
        &mut self,
        _: Range<usize>,
        _: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        None
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: 0..0,
            reversed: false,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        None
    }

    fn unmark_text(&mut self, _: &mut Window, _: &mut Context<Self>) {}

    fn replace_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(emoji) = icon::emoji(text) {
            cx.emit(PickerEvent::Pick(Some(emoji.to_owned())));
        }
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        _: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) {
    }

    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        Some(bounds)
    }

    fn character_index_for_point(
        &mut self,
        _: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }
}

impl Render for IconPicker {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (picker, focus) = (cx.entity(), self.focus.clone());
        let input = canvas(
            |_, _, _| (),
            move |bounds, _, window, cx| {
                window.handle_input(&focus, ElementInputHandler::new(bounds, picker), cx);
            },
        );
        let icons = icon::NAMES.iter().map(|name| {
            let cell = div()
                .id(*name)
                .size(px(26.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(5.))
                .hover(|style| style.bg(theme::hsla(theme::active())))
                .children(icon::render(
                    Some(name),
                    px(15.),
                    theme::hsla(theme::FOREGROUND),
                ))
                .on_click(cx.listener(move |_, _, _, cx| {
                    cx.emit(PickerEvent::Pick(Some((*name).to_owned())));
                }));
            if self.current.as_deref() == Some(*name) {
                cell.bg(theme::hsla(theme::SELECTION))
            } else {
                cell
            }
        });
        let button = |id: &'static str, label: &'static str| {
            div()
                .id(id)
                .px(px(6.))
                .py(px(3.))
                .rounded(px(5.))
                .text_color(theme::hsla(theme::MUTED))
                .hover(|style| {
                    style
                        .bg(theme::hsla(theme::active()))
                        .text_color(theme::hsla(theme::FOREGROUND))
                })
                .child(label)
        };
        let emoji =
            button("emoji", "Emoji…").on_click(|_, window, _| window.show_character_palette());
        let remove = self.current.is_some().then(|| {
            button("remove", "Quitar")
                .on_click(cx.listener(|_, _, _, cx| cx.emit(PickerEvent::Pick(None))))
        });
        div()
            .relative()
            .flex_none()
            .mx(px(8.))
            .p(px(7.))
            .rounded(px(8.))
            .bg(theme::hsla(theme::hover()))
            .text_size(px(12.))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key_down))
            .child(input.absolute().size_full())
            .child(
                div()
                    .px(px(6.))
                    .pb(px(5.))
                    .truncate()
                    .text_color(theme::hsla(theme::MUTED))
                    .child(self.title.clone()),
            )
            .child(div().flex().flex_wrap().children(icons))
            .child(
                div()
                    .pt(px(5.))
                    .flex()
                    .justify_between()
                    .child(emoji)
                    .children(remove),
            )
    }
}
