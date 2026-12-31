//! Pintado de la grilla.

use alacritty_terminal::vte::ansi::{CursorShape, Rgb};
use gpui::{
    App, BorderStyle, Bounds, CursorStyle, Element, ElementId, ElementInputHandler, Entity, Font,
    FontFallbacks, FontFeatures, GlobalElementId, Hitbox, HitboxBehavior, InspectorElementId,
    LayoutId, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PaintQuad, Pixels, Point, ScrollEvent,
    ShapedLine, SharedString, Size, StrikethroughStyle, Style, TextAlign, TextRun, UnderlineStyle,
    Window, fill, outline, point, px, relative, size,
};

use super::{
    snapshot::{Cursor, RunStyle, snapshot},
    terminal_view::{GridLayout, TerminalView},
};
use crate::theme;

const FONT_FAMILY: &str = "JetBrains Mono";
const FONT_SIZE: Pixels = px(13.);

pub struct TerminalElement {
    view: Entity<TerminalView>,
}

impl TerminalElement {
    pub fn new(view: Entity<TerminalView>) -> Self {
        Self { view }
    }
}

pub struct Frame {
    hitbox: Hitbox,
    fills: Vec<PaintQuad>,
    cursor: Option<PaintQuad>,
    cursor_bounds: Option<Bounds<Pixels>>,
    lines: Vec<(Point<Pixels>, ShapedLine)>,
    composing: Option<(PaintQuad, Point<Pixels>, ShapedLine)>,
    line_height: Pixels,
}

fn terminal_font() -> Font {
    Font {
        // Una ligadura uniría celdas que el programa trata por separado.
        features: FontFeatures::disable_ligatures(),
        fallbacks: Some(FontFallbacks::from_fonts(vec!["Menlo".to_owned()])),
        ..gpui::font(FONT_FAMILY)
    }
}

fn cell_size(font: &Font, window: &Window) -> Size<Pixels> {
    let text = window.text_system();
    let id = text.resolve_font(font);
    // Alto exacto de la fuente: con más interlineado los marcos de los programas se cortan.
    let height = text.ascent(id, FONT_SIZE) + text.descent(id, FONT_SIZE).abs();
    size(text.layout_width(id, FONT_SIZE, 'm'), height.ceil())
}

fn text_run(len: usize, font: &Font, color: Rgb, style: RunStyle) -> TextRun {
    let color = theme::hsla(color);
    let mut font = font.clone();
    if style.bold {
        font = font.bold();
    }
    if style.italic {
        font = font.italic();
    }
    TextRun {
        len,
        font,
        color,
        background_color: None,
        underline: style.underline.then_some(UnderlineStyle {
            color: Some(color),
            thickness: px(1.),
            wavy: style.undercurl,
        }),
        strikethrough: style.strikeout.then_some(StrikethroughStyle {
            color: Some(color),
            thickness: px(1.),
        }),
    }
}

fn cursor_quad(cursor: &Cursor, bounds: Bounds<Pixels>) -> PaintQuad {
    let color = theme::hsla(cursor.color);
    let thickness = px(2.);
    match cursor.shape {
        CursorShape::Beam => fill(
            Bounds::new(bounds.origin, size(thickness, bounds.size.height)),
            color,
        ),
        CursorShape::Underline => fill(
            Bounds::new(
                point(bounds.left(), bounds.bottom() - thickness),
                size(bounds.size.width, thickness),
            ),
            color,
        ),
        CursorShape::HollowBlock => outline(bounds, color, BorderStyle::Solid),
        CursorShape::Block | CursorShape::Hidden => fill(bounds, color),
    }
}

impl Element for TerminalElement {
    type RequestLayoutState = ();
    type PrepaintState = Frame;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = relative(1.).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Frame {
        let font = terminal_font();
        let layout = GridLayout::new(bounds, cell_size(&font, window));
        let cell = layout.cell;

        let view = self.view.read(cx);
        let focused = view.focus().is_focused(window) && window.is_window_active();
        let composing = view.composing().to_owned();
        let session = view.session().clone();
        let snapshot = session.update(cx, |session, _| {
            session.set_size(layout.window_size());
            snapshot(&session.take_frame().lock(), focused)
        });
        // Desde aquí `Term` ya está libre.

        let cell_bounds = |line: usize, col: usize, cells: usize| {
            Bounds::new(
                point(
                    bounds.left() + cell.width * col as f32,
                    bounds.top() + cell.height * line as f32,
                ),
                size(cell.width * cells as f32, cell.height),
            )
        };

        let mut fills = Vec::new();
        if snapshot.background != theme::BACKGROUND {
            fills.push(fill(bounds, theme::hsla(snapshot.background)));
        }
        let mut lines = Vec::new();
        for (line, row) in snapshot.rows.into_iter().enumerate() {
            fills.extend(row.fills.iter().map(|area| {
                fill(
                    cell_bounds(line, area.col, area.cells),
                    theme::hsla(area.color),
                )
            }));
            for run in row.runs {
                let style = text_run(run.text.len(), &font, run.fg, run.style);
                // Los caracteres anchos o combinados van solos: no hay columnas que cuadrar.
                let width = (run.cells == run.text.chars().count()).then_some(cell.width);
                let shaped = window.text_system().shape_line(
                    SharedString::from(run.text),
                    FONT_SIZE,
                    &[style],
                    width,
                );
                lines.push((cell_bounds(line, run.col, 1).origin, shaped));
            }
        }

        let cursor_bounds = snapshot
            .cursor
            .map(|cursor| cell_bounds(cursor.line, cursor.col, cursor.cells));
        let composing = cursor_bounds
            .filter(|_| !composing.is_empty())
            .map(|cursor| {
                let style = RunStyle {
                    underline: true,
                    ..Default::default()
                };
                let run = text_run(composing.len(), &font, theme::FOREGROUND, style);
                let line = window.text_system().shape_line(
                    SharedString::from(composing),
                    FONT_SIZE,
                    &[run],
                    None,
                );
                let area = Bounds::new(cursor.origin, size(line.width(), cell.height));
                let background = fill(area, theme::hsla(theme::BACKGROUND));
                (background, cursor.origin, line)
            });

        self.view.update(cx, |view, _| {
            view.layout = Some(layout);
            view.cursor_bounds = cursor_bounds;
        });
        Frame {
            hitbox: window.insert_hitbox(bounds, HitboxBehavior::Normal),
            fills,
            cursor: snapshot
                .cursor
                .zip(cursor_bounds)
                .map(|(cursor, bounds)| cursor_quad(&cursor, bounds)),
            cursor_bounds,
            lines,
            composing,
            line_height: cell.height,
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        frame: &mut Frame,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus = self.view.read(cx).focus().clone();
        window.handle_input(
            &focus,
            ElementInputHandler::new(frame.cursor_bounds.unwrap_or(bounds), self.view.clone()),
            cx,
        );
        window.set_cursor_style(CursorStyle::IBeam, &frame.hitbox);

        for quad in frame.fills.drain(..).chain(frame.cursor.take()) {
            window.paint_quad(quad);
        }
        let mut paint_line = |origin, line: &ShapedLine, window: &mut Window| {
            if let Err(error) =
                line.paint(origin, frame.line_height, TextAlign::Left, None, window, cx)
            {
                log::error!("no se pudo pintar una línea: {error:#}");
            }
        };
        for (origin, line) in &frame.lines {
            paint_line(*origin, line, window);
        }
        if let Some((background, origin, line)) = frame.composing.take() {
            window.paint_quad(background);
            paint_line(origin, &line, window);
        }

        // Escuchas de ventana y no de elemento: el arrastre continúa fuera de la grilla.
        let (view, hitbox) = (self.view.clone(), frame.hitbox.clone());
        window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
            if phase.bubble() && hitbox.is_hovered(window) {
                view.update(cx, |view, cx| view.on_mouse_down(event, window, cx));
            }
        });
        let (view, hitbox) = (self.view.clone(), frame.hitbox.clone());
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
            if phase.bubble() {
                let hovered = hitbox.is_hovered(window);
                view.update(cx, |view, cx| view.on_mouse_move(event, hovered, cx));
            }
        });
        let view = self.view.clone();
        window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
            if phase.bubble() {
                view.update(cx, |view, cx| view.on_mouse_up(event, cx));
            }
        });
        let (view, hitbox) = (self.view.clone(), frame.hitbox.clone());
        window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
            if phase.bubble() && hitbox.should_handle_scroll(window) {
                view.update(cx, |view, cx| view.on_scroll(event, cx));
            }
        });
    }
}
