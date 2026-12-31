//! Campo de texto de una línea, para renombrar y buscar. El cursor siempre está al final.

use std::ops::Range;

use gpui::{
    Bounds, Context, ElementInputHandler, EntityInputHandler, EventEmitter, FocusHandle,
    InteractiveElement, IntoElement, KeyDownEvent, ParentElement, Pixels, Point, Render, Styled,
    Subscription, UTF16Selection, Window, canvas, div, px,
};

use crate::{
    app::{Paste, SelectAll},
    theme,
};

pub enum FieldEvent {
    Changed,
    Submit { shift: bool },
    Cancel,
    Blur,
}

pub struct TextField {
    focus: FocusHandle,
    text: String,
    /// Bytes finales de `text` aún en composición (teclas muertas).
    composing: usize,
    /// Todo el texto está seleccionado: lo primero que se escriba lo sustituye.
    pristine: bool,
    _blur: Subscription,
}

impl EventEmitter<FieldEvent> for TextField {}

impl TextField {
    pub fn new(text: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let blur = cx.on_blur(&focus, window, |_, _, cx| cx.emit(FieldEvent::Blur));
        Self {
            focus,
            text,
            composing: 0,
            pristine: true,
            _blur: blur,
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// Vuelve a escribir en él, con todo seleccionado.
    pub fn select_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        self.pristine = !self.text.is_empty();
        cx.notify();
    }

    fn insert(&mut self, text: &str, composing: bool, cx: &mut Context<Self>) {
        if self.pristine {
            self.text.clear();
            self.pristine = false;
        }
        self.text.truncate(self.text.len() - self.composing);
        let before = self.text.len();
        self.text
            .extend(text.chars().filter(|char| !char.is_control()));
        self.composing = if composing {
            self.text.len() - before
        } else {
            0
        };
        cx.emit(FieldEvent::Changed);
        cx.notify();
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        match event.keystroke.key.as_str() {
            "enter" => cx.emit(FieldEvent::Submit {
                shift: event.keystroke.modifiers.shift,
            }),
            "escape" => cx.emit(FieldEvent::Cancel),
            "backspace" => {
                if self.pristine || event.keystroke.modifiers.platform {
                    self.text.clear();
                } else {
                    self.text.pop();
                }
                self.pristine = false;
                cx.emit(FieldEvent::Changed);
                cx.notify();
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    fn paste(&mut self, _: &Paste, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            self.insert(&text, false, cx);
        }
    }
}

impl EntityInputHandler for TextField {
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
        let end = self.text.encode_utf16().count();
        Some(UTF16Selection {
            range: end..end,
            reversed: false,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        let start = self.text.len() - self.composing;
        let units = |text: &str| text.encode_utf16().count();
        (self.composing > 0).then(|| units(&self.text[..start])..units(&self.text))
    }

    fn unmark_text(&mut self, _: &mut Window, _: &mut Context<Self>) {
        self.composing = 0;
    }

    fn replace_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.insert(text, false, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.insert(text, true, cx);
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

impl Render for TextField {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (editor, focus) = (cx.entity(), self.focus.clone());
        let input = canvas(
            |_, _, _| (),
            move |bounds, _, window, cx| {
                window.handle_input(&focus, ElementInputHandler::new(bounds, editor), cx);
            },
        );
        let text = div()
            .whitespace_nowrap()
            .rounded(px(2.))
            .child(self.text.clone());
        let text = if self.pristine {
            text.bg(theme::hsla(theme::SELECTION))
        } else {
            text
        };
        div()
            .relative()
            .flex()
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .items_center()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key_down))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(|field, _: &SelectAll, window, cx| {
                field.select_all(window, cx);
            }))
            .child(text)
            .child(
                div()
                    .w(px(1.))
                    .h(px(14.))
                    .flex_none()
                    .bg(theme::hsla(theme::CURSOR)),
            )
            .child(input.absolute().size_full())
    }
}
