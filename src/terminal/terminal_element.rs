//! Pintado de la grilla.

use alacritty_terminal::{
    grid::Dimensions,
    vte::ansi::{CursorShape, Rgb},
};
use gpui::{
    App, BorderStyle, Bounds, CursorStyle, Element, ElementId, ElementInputHandler, Entity, Font,
    FontFallbacks, FontFeatures, GlobalElementId, Hitbox, HitboxBehavior, InspectorElementId,
    LayoutId, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PaintQuad, Pixels, Point, ScrollEvent,
    ShapedLine, SharedString, Size, StrikethroughStyle, Style, TextAlign, TextRun, UnderlineStyle,
    Window, fill, outline, point, px, relative, size,
};

use super::{
    commands::{Prompt, nth_command, prompts, sticky},
    snapshot::{Cursor, Row, RunStyle, lines, snapshot},
    terminal_view::{GridLayout, MARGIN, TerminalView},
};
use crate::{config::Config, theme};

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
    /// Subrayado del enlace bajo el puntero.
    underlines: Vec<PaintQuad>,
    cursor: Option<PaintQuad>,
    cursor_bounds: Option<Bounds<Pixels>>,
    lines: Vec<(Point<Pixels>, ShapedLine)>,
    suggestion: Option<(Point<Pixels>, ShapedLine)>,
    composing: Option<(PaintQuad, Point<Pixels>, ShapedLine)>,
    /// Orden fija arriba, encima de todo lo demás.
    sticky: Option<StickyFrame>,
    line_height: Pixels,
}

struct StickyFrame {
    hitbox: Hitbox,
    fills: Vec<PaintQuad>,
    lines: Vec<(Point<Pixels>, ShapedLine)>,
}

fn terminal_font(family: &str) -> Font {
    Font {
        // Una ligadura uniría celdas que el programa trata por separado.
        features: FontFeatures::disable_ligatures(),
        fallbacks: Some(FontFallbacks::from_fonts(vec!["Menlo".to_owned()])),
        ..gpui::font(family.to_owned())
    }
}

fn cell_size(font: &Font, font_size: Pixels, window: &Window) -> Size<Pixels> {
    let text = window.text_system();
    let id = text.resolve_font(font);
    // Alto exacto de la fuente: con más interlineado los marcos de los programas se cortan.
    let height = text.ascent(id, font_size) + text.descent(id, font_size).abs();
    size(text.layout_width(id, font_size, 'm'), height.ceil())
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

/// Parte de `text` que cabe en `cells` celdas. Se corta antes de un carácter que no sea de una
/// sola celda: no compensa descuadrar la línea por una sugerencia.
fn fitting(text: &str, cells: usize) -> Option<&str> {
    let end = text
        .char_indices()
        .take(cells)
        .take_while(|(_, char)| *char < '\u{300}')
        .last()
        .map(|(index, char)| index + char.len_utf8())?;
    Some(&text[..end])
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
        let config = Config::get(cx).font;
        let font_size = px(Config::font_size(cx));
        let font = terminal_font(&config.family);
        let layout = GridLayout::new(bounds, cell_size(&font, font_size, window));
        let cell = layout.cell;

        let view = self.view.read(cx);
        let focused = view.focus().is_focused(window) && window.is_window_active();
        let composing = view.composing().to_owned();
        let suggestion = view.suggestion().map(str::to_owned);
        let link = view.link().cloned();
        let session = view.session().clone();
        let selected = view.selected_command();
        let (snapshot, command, prompts, sticky) = session.update(cx, |session, _| {
            session.set_size(layout.window_size());
            let term = session.take_frame().lock();
            let command = selected.and_then(|back| nth_command(&term, back));
            let top = -(term.grid().display_offset() as i32);
            let prompts = prompts(&term, top, top + term.screen_lines() as i32 - 1);
            let sticky = sticky(&term).map(|it| lines(&term, it.first..=it.last));
            (snapshot(&term, focused), command, prompts, sticky)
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
        if snapshot.background != theme::background() {
            fills.push(fill(bounds, theme::hsla(snapshot.background)));
        }
        let band = |line: usize, rows: usize| {
            Bounds::new(
                point(bounds.left() - MARGIN, cell_bounds(line, 0, 1).top()),
                size(bounds.size.width + MARGIN * 2., cell.height * rows as f32),
            )
        };
        let divider = |top: Pixels| {
            let line = Bounds::new(
                point(bounds.left() - MARGIN, top),
                size(bounds.size.width + MARGIN * 2., px(1.)),
            );
            fill(line, theme::hsla(theme::divider(snapshot.background)))
        };
        let band_color = theme::hsla(theme::prompt(snapshot.background));
        // Franja de lo escrito, hasta los bordes, y línea que la separa de lo anterior.
        let row = |line: i32| line + snapshot.display_offset as i32;
        for Prompt { first, last } in &prompts {
            let shown = row(*first).max(0)..=row(*last).min(layout.lines as i32 - 1);
            if shown.is_empty() {
                continue;
            }
            let rows = shown.end() - shown.start() + 1;
            let area = band(*shown.start() as usize, rows as usize);
            fills.push(fill(area, band_color));
            // Arriba del todo no separa de nada.
            if row(*first) > 0 {
                fills.push(divider(area.top()));
            }
        }
        // Debajo del texto y encima de los fondos.
        let mut highlights = Vec::new();
        let top = snapshot.history as i64 - snapshot.display_offset as i64;
        for (found, current) in self.view.read(cx).matches(top, layout.lines) {
            let color = if current {
                theme::CURRENT_MATCH
            } else {
                theme::MATCH
            };
            for line in found.start.0.max(top)..=found.end.0.min(top + layout.lines as i64 - 1) {
                let first = if line == found.start.0 {
                    found.start.1
                } else {
                    0
                };
                let last = if line == found.end.0 {
                    found.end.1
                } else {
                    layout.cols - 1
                };
                let area = cell_bounds((line - top) as usize, first, last + 1 - first);
                highlights.push(fill(area, theme::hsla(color)));
            }
        }
        // Barra junto a la orden elegida, en el margen.
        if let Some(command) = command {
            let offset = snapshot.display_offset as i32;
            let first = (command.prompt + offset).max(0);
            let last = (command.end.max(command.output - 1) + offset).min(layout.lines as i32 - 1);
            if first <= last {
                let area = cell_bounds(first as usize, 0, 1);
                let bar = Bounds::new(
                    point(bounds.left() - px(7.), area.top()),
                    size(px(3.), cell.height * (last - first + 1) as f32),
                );
                fills.push(fill(bar, theme::hsla(theme::palette(4))).corner_radii(px(1.5)));
            }
        }
        let place = |line: usize,
                     row: Row,
                     fills: &mut Vec<PaintQuad>,
                     lines: &mut Vec<(Point<Pixels>, ShapedLine)>,
                     window: &Window| {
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
                    font_size,
                    &[style],
                    width,
                );
                lines.push((cell_bounds(line, run.col, 1).origin, shaped));
            }
        };
        let mut lines = Vec::new();
        for (line, row) in snapshot.rows.into_iter().enumerate() {
            place(line, row, &mut fills, &mut lines, window);
        }
        let sticky = sticky.map(|rows| {
            let area = band(0, rows.len());
            let mut fills = vec![fill(area, band_color)];
            let mut lines = Vec::new();
            for (line, row) in rows.into_iter().enumerate() {
                place(line, row, &mut fills, &mut lines, window);
            }
            fills.push(divider(area.bottom()));
            (area, fills, lines)
        });

        let underlines = link.iter().flat_map(|link| {
            (link.start.line.0..=link.end.line.0).filter_map(|line| {
                let row = usize::try_from(line + snapshot.display_offset as i32).ok()?;
                let first = if line == link.start.line.0 {
                    link.start.column.0
                } else {
                    0
                };
                let last = if line == link.end.line.0 {
                    link.end.column.0
                } else {
                    layout.cols - 1
                };
                let area = cell_bounds(row, first, last + 1 - first);
                let line = Bounds::new(
                    point(area.left(), area.bottom() - px(2.)),
                    size(area.size.width, px(1.)),
                );
                (row < layout.lines).then(|| fill(line, theme::hsla(theme::FOREGROUND)))
            })
        });
        let underlines = underlines.collect();

        let cursor_bounds = snapshot
            .cursor
            .map(|cursor| cell_bounds(cursor.line, cursor.col, cursor.cells));
        let suggestion = suggestion
            .filter(|_| focused && composing.is_empty())
            .and_then(|text| Some(fitting(&text, snapshot.free_cells)?.to_owned()))
            .zip(snapshot.cursor)
            .zip(cursor_bounds)
            .map(|((visible, cursor), bounds)| {
                // El primer carácter queda bajo el cursor de bloque: se pinta en negativo.
                let first = visible.chars().next().map_or(0, char::len_utf8);
                let under = if cursor.shape == CursorShape::Block {
                    theme::background()
                } else {
                    theme::GHOST
                };
                let style = RunStyle::default();
                let mut runs = vec![text_run(first, &font, under, style)];
                if visible.len() > first {
                    runs.push(text_run(visible.len() - first, &font, theme::GHOST, style));
                }
                let line = window.text_system().shape_line(
                    SharedString::from(visible),
                    font_size,
                    &runs,
                    Some(cell.width),
                );
                (bounds.origin, line)
            });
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
                    font_size,
                    &[run],
                    None,
                );
                let area = Bounds::new(cursor.origin, size(line.width(), cell.height));
                let written = snapshot.cursor.is_some_and(|cursor| {
                    let within = |it: &Prompt| {
                        (row(it.first)..=row(it.last)).contains(&(cursor.line as i32))
                    };
                    prompts.iter().any(within)
                });
                let color = if written {
                    theme::prompt(snapshot.background)
                } else {
                    snapshot.background
                };
                let background = fill(area, theme::hsla(color));
                (background, cursor.origin, line)
            });

        fills.extend(highlights);
        self.view.update(cx, |view, _| {
            view.layout = Some(layout);
            view.cursor_bounds = cursor_bounds;
            view.set_suggestion_visible(suggestion.is_some());
        });
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        Frame {
            sticky: sticky.map(|(area, fills, lines)| StickyFrame {
                hitbox: window.insert_hitbox(area, HitboxBehavior::Normal),
                fills,
                lines,
            }),
            hitbox,
            fills,
            underlines,
            cursor: snapshot
                .cursor
                .zip(cursor_bounds)
                .map(|(cursor, bounds)| cursor_quad(&cursor, bounds)),
            cursor_bounds,
            lines,
            suggestion,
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
        let style = if frame.underlines.is_empty() {
            CursorStyle::IBeam
        } else {
            CursorStyle::PointingHand
        };
        window.set_cursor_style(style, &frame.hitbox);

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
        for quad in frame.underlines.drain(..) {
            window.paint_quad(quad);
        }
        if let Some((origin, line)) = &frame.suggestion {
            paint_line(*origin, line, window);
        }
        if let Some((background, origin, line)) = frame.composing.take() {
            window.paint_quad(background);
            paint_line(origin, &line, window);
        }
        if let Some(sticky) = frame.sticky.take() {
            window.set_cursor_style(CursorStyle::PointingHand, &sticky.hitbox);
            for quad in sticky.fills {
                window.paint_quad(quad);
            }
            for (origin, line) in &sticky.lines {
                paint_line(*origin, line, window);
            }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suggestions_are_cut_to_the_free_space() {
        assert_eq!(fitting("test --all", 4), Some("test"));
        assert_eq!(fitting("año", 10), Some("año"));
        assert_eq!(fitting("a日", 10), Some("a"));
        assert_eq!(fitting("test", 0), None);
    }
}
