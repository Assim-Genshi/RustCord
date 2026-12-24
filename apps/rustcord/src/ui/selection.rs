//! Selecting text across chat messages, as a browser does: dragging from
//! text or from the empty space beside it selects the text aligned with the
//! pointer, double-clicking drags word by word and triple-clicking drags
//! line by line.

use eframe::egui::epaint::text::cursor::RCursor;
use eframe::egui::text::CCursor;
use eframe::egui::text_selection::CursorRange;
use eframe::egui::{
    self, Color32, CursorIcon, Event, Galley, Id, Key, Label, Pos2, Rect, Shape, Ui, WidgetText,
};
use std::ops::Range;
use std::sync::Arc;

fn blocks_id() -> Id {
    Id::new("message_text_selection_blocks")
}

fn collecting_id() -> Id {
    Id::new("message_text_selection_collecting")
}

fn state_id() -> Id {
    Id::new("message_text_selection_state")
}

#[derive(Clone)]
struct TextBlock {
    id: Id,
    group: u64,
    /// The logical line a piece of markdown text belongs to; `None` for
    /// blocks that hold their own newlines (code).
    line: Option<u64>,
    pos: Pos2,
    galley: Arc<Galley>,
    slot: egui::layers::ShapeIdx,
    clip: Rect,
}

impl TextBlock {
    fn rect(&self) -> Rect {
        Rect::from_min_size(self.pos, self.galley.size())
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Granularity {
    Char,
    Word,
    Line,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Endpoint {
    block: Id,
    index: usize,
}

#[derive(Clone, Copy, Debug)]
struct Selection {
    origin: Endpoint,
    focus: Endpoint,
    mode: Granularity,
    dragging: bool,
}

#[derive(Clone, Default)]
struct State {
    view: u64,
    selection: Option<Selection>,
    last_press: Option<(f64, Pos2, u8)>,
    /// The input time last applied, so a discarded extra pass of the same
    /// frame doesn't apply the same press twice.
    last_time: Option<f64>,
}

/// Starts collecting the text blocks drawn by this frame's message list.
pub(super) fn begin_frame(ctx: &egui::Context) {
    ctx.data_mut(|d| {
        d.insert_temp(blocks_id(), Vec::<TextBlock>::new());
        d.insert_temp(collecting_id(), true);
    });
}

/// A label that takes part in the chat's selection while the message list is
/// being drawn; anywhere else it stays an ordinary selectable label.
pub(super) fn text_label(
    ui: &mut Ui,
    text: impl Into<WidgetText>,
    id: Id,
    group: u64,
    line: Option<u64>,
    wrap: bool,
) -> egui::Response {
    let collecting = ui
        .ctx()
        .data(|d| d.get_temp::<bool>(collecting_id()).unwrap_or(false));
    if !collecting {
        let label = Label::new(text);
        let label = if wrap { label.wrap() } else { label };
        return ui.add(label);
    }
    let mut label = Label::new(text).selectable(false);
    if wrap {
        label = label.wrap();
    }
    let (pos, galley, response) = label.layout_in_ui(ui);
    let slot = ui.painter().add(Shape::Noop);
    ui.painter()
        .galley(pos, galley.clone(), ui.visuals().text_color());
    let block = TextBlock {
        id,
        group,
        line,
        pos,
        galley,
        slot,
        clip: ui.clip_rect(),
    };
    ui.ctx().data_mut(|d| {
        d.get_temp_mut_or_default::<Vec<TextBlock>>(blocks_id())
            .push(block);
    });
    response
}

/// Applies the pointer and keyboard to this frame's text blocks, paints the
/// selection behind them and copies it on Ctrl+C.
pub(super) fn finish(ui: &Ui, view: u64, list_rect: Rect) {
    let (blocks, collecting) = ui.ctx().data_mut(|d| {
        let blocks = d
            .remove_temp::<Vec<TextBlock>>(blocks_id())
            .unwrap_or_default();
        let collecting = d.remove_temp::<bool>(collecting_id()).unwrap_or(false);
        (blocks, collecting)
    });
    if !collecting {
        return;
    }
    let mut state: State = ui
        .ctx()
        .data(|d| d.get_temp(state_id()))
        .unwrap_or_default();
    if state.view != view {
        state = State {
            view,
            ..Default::default()
        };
    }
    let time = ui.input(|i| i.time);
    let pointer = ui.input(|i| i.pointer.interact_pos().or_else(|| i.pointer.hover_pos()));
    let press = ui.input(|i| i.pointer.primary_pressed());
    let down = ui.input(|i| i.pointer.primary_down());
    let release = ui.input(|i| i.pointer.primary_released());
    let escape = ui.input(|i| i.key_pressed(Key::Escape));
    let copy = ui.input(|i| i.events.iter().any(|e| matches!(e, Event::Copy)));

    if state.last_time != Some(time) {
        state.last_time = Some(time);
        if escape {
            state.selection = None;
            state.last_press = None;
        }

        // The right-hand gutter is the scrollbar, not text to select from.
        let selectable_area = Rect::from_min_max(
            list_rect.min,
            egui::pos2(list_rect.right() - 16.0, list_rect.bottom()),
        );
        if press {
            if let Some(pos) = pointer {
                let over_list = ui.rect_contains_pointer(list_rect);
                if !over_list
                    || (!selectable_area.contains(pos)
                        && !blocks.iter().any(|b| b.rect().contains(pos)))
                {
                    state.selection = None;
                    state.last_press = None;
                } else {
                    let count = next_click_count(state.last_press, time, pos);
                    state.last_press = Some((time, pos, count));
                    let mode = match count {
                        2 => Granularity::Word,
                        3 => Granularity::Line,
                        _ => Granularity::Char,
                    };
                    state.selection = nearest_point(&blocks, pos).map(|(block, index)| {
                        let point = Endpoint {
                            block: blocks[block].id,
                            index,
                        };
                        Selection {
                            origin: point,
                            focus: point,
                            mode,
                            dragging: true,
                        }
                    });
                }
            }
        }

        if let Some(selection) = state.selection.as_mut() {
            if selection.dragging {
                if let Some(pos) = pointer {
                    if let Some((block, index)) = nearest_point(&blocks, pos) {
                        selection.focus = Endpoint {
                            block: blocks[block].id,
                            index,
                        };
                    }
                }
                if release || !down {
                    selection.dragging = false;
                }
            }
        }
    }

    let resolved = state.selection.as_ref().and_then(|s| resolve(s, &blocks));
    if state.selection.is_some()
        && resolved.is_none()
        && !state.selection.as_ref().is_some_and(|s| s.dragging)
    {
        state.selection = None;
    }

    if let Some((start_block, start_index, end_block, end_index)) = resolved {
        let color = ui.visuals().selection.bg_fill;
        for (i, block) in blocks.iter().enumerate() {
            let Some(range) = block_range(i, start_block, start_index, end_block, end_index, block)
            else {
                continue;
            };
            let shapes = selection_shapes(block, range, color);
            if !shapes.is_empty() {
                ui.painter().set(block.slot, Shape::Vec(shapes));
            }
        }
        if copy {
            let text = selected_text(&blocks, start_block, start_index, end_block, end_index);
            if !text.is_empty() {
                ui.ctx().copy_text(text);
            }
        }
    }

    let dragging = state.selection.as_ref().is_some_and(|s| s.dragging);
    let over_text = ui.rect_contains_pointer(list_rect)
        && pointer.is_some_and(|pos| blocks.iter().any(|b| b.rect().contains(pos)));
    if dragging || over_text {
        ui.ctx().set_cursor_icon(CursorIcon::Text);
    }
    ui.ctx().data_mut(|d| d.insert_temp(state_id(), state));
}

fn next_click_count(last: Option<(f64, Pos2, u8)>, time: f64, pos: Pos2) -> u8 {
    // egui's defaults (`InputOptions`): close in time and place, and the
    // fourth click starts again at one.
    const MAX_DIST: f32 = 6.0;
    const MAX_DELAY: f64 = 0.3;
    match last {
        Some((at, previous, count))
            if count < 3 && time - at <= MAX_DELAY && previous.distance(pos) <= MAX_DIST =>
        {
            count + 1
        }
        _ => 1,
    }
}

/// The character position nearest `pos`, preferring the row closest in height
/// and then the piece closest horizontally on that row.
fn nearest_point(blocks: &[TextBlock], pos: Pos2) -> Option<(usize, usize)> {
    let mut best: Option<(f32, f32, usize, usize)> = None;
    for (bi, block) in blocks.iter().enumerate() {
        for (ri, row) in block.galley.rows.iter().enumerate() {
            let rect = row.rect.translate(block.pos.to_vec2());
            let dy = if pos.y < rect.top() {
                rect.top() - pos.y
            } else if pos.y > rect.bottom() {
                pos.y - rect.bottom()
            } else {
                0.0
            };
            let dx = if pos.x < rect.left() {
                rect.left() - pos.x
            } else if pos.x > rect.right() {
                pos.x - rect.right()
            } else {
                0.0
            };
            let better = match best {
                None => true,
                Some((by, bx, _, _)) => dy < by - 0.001 || ((dy - by).abs() <= 0.001 && dx < bx),
            };
            if better {
                let column = row.char_at(pos.x - block.pos.x);
                let cursor = block.galley.from_rcursor(RCursor { row: ri, column });
                best = Some((dy, dx, bi, cursor.ccursor.index));
            }
        }
    }
    best.map(|(_, _, block, index)| (block, index))
}

fn word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn word_bounds(text: &str, char_index: usize) -> Range<usize> {
    let chars: Vec<char> = text.chars().collect();
    if chars.is_empty() {
        return 0..0;
    }
    let i = char_index.min(chars.len());
    let (mut start, mut end) = if i < chars.len() && word_char(chars[i]) {
        (i, i)
    } else if i > 0 && word_char(chars[i - 1]) {
        (i - 1, i)
    } else if i < chars.len() {
        (i, i)
    } else {
        (i - 1, i)
    };
    if word_char(chars[start]) {
        while start > 0 && word_char(chars[start - 1]) {
            start -= 1;
        }
        while end < chars.len() && word_char(chars[end]) {
            end += 1;
        }
    } else {
        let space = chars[start].is_whitespace();
        while start > 0 && !word_char(chars[start - 1]) && chars[start - 1].is_whitespace() == space
        {
            start -= 1;
        }
        while end < chars.len() && !word_char(chars[end]) && chars[end].is_whitespace() == space {
            end += 1;
        }
    }
    start..end
}

fn line_bounds(text: &str, char_index: usize) -> Range<usize> {
    let chars: Vec<char> = text.chars().collect();
    if chars.is_empty() {
        return 0..0;
    }
    let probe = char_index.min(chars.len()).min(chars.len() - 1);
    let mut start = probe;
    while start > 0 && chars[start - 1] != '\n' {
        start -= 1;
    }
    let mut end = probe;
    while end < chars.len() && chars[end] != '\n' {
        end += 1;
    }
    start..end
}

/// The selected range in character offsets, expanded for words or lines.
fn resolve(selection: &Selection, blocks: &[TextBlock]) -> Option<(usize, usize, usize, usize)> {
    let origin_block = blocks.iter().position(|b| b.id == selection.origin.block)?;
    let focus_block = blocks.iter().position(|b| b.id == selection.focus.block)?;
    let origin_index = selection
        .origin
        .index
        .min(blocks[origin_block].galley.text().chars().count());
    let focus_index = selection
        .focus
        .index
        .min(blocks[focus_block].galley.text().chars().count());
    let origin_before =
        origin_block < focus_block || (origin_block == focus_block && origin_index <= focus_index);
    let (start_block, start_index, end_block, end_index) = if origin_before {
        (origin_block, origin_index, focus_block, focus_index)
    } else {
        (focus_block, focus_index, origin_block, origin_index)
    };
    match selection.mode {
        Granularity::Char => Some((start_block, start_index, end_block, end_index)),
        Granularity::Word => {
            let start = word_bounds(blocks[start_block].galley.text(), start_index).start;
            let end = word_bounds(blocks[end_block].galley.text(), end_index).end;
            Some((start_block, start, end_block, end))
        }
        Granularity::Line => {
            let (start_block, start_index) = match blocks[start_block].line {
                Some(key) => {
                    let mut first = start_block;
                    while first > 0 && blocks[first - 1].line == Some(key) {
                        first -= 1;
                    }
                    (first, 0)
                }
                None => (
                    start_block,
                    line_bounds(blocks[start_block].galley.text(), start_index).start,
                ),
            };
            let (end_block, end_index) = match blocks[end_block].line {
                Some(key) => {
                    let mut last = end_block;
                    while last + 1 < blocks.len() && blocks[last + 1].line == Some(key) {
                        last += 1;
                    }
                    (last, blocks[last].galley.text().chars().count())
                }
                None => (
                    end_block,
                    line_bounds(blocks[end_block].galley.text(), end_index).end,
                ),
            };
            Some((start_block, start_index, end_block, end_index))
        }
    }
}

fn block_range(
    i: usize,
    start_block: usize,
    start_index: usize,
    end_block: usize,
    end_index: usize,
    block: &TextBlock,
) -> Option<Range<usize>> {
    let count = block.galley.text().chars().count();
    if i < start_block || i > end_block {
        return None;
    }
    let start = if i == start_block {
        start_index.min(count)
    } else {
        0
    };
    let end = if i == end_block {
        end_index.min(count)
    } else {
        count
    };
    (start < end).then_some(start..end)
}

fn selection_shapes(block: &TextBlock, range: Range<usize>, color: Color32) -> Vec<Shape> {
    let start = block.galley.from_ccursor(CCursor {
        index: range.start,
        prefer_next_row: true,
    });
    let end = block.galley.from_ccursor(CCursor {
        index: range.end,
        prefer_next_row: false,
    });
    let range = CursorRange::two(start, end);
    let [from, to] = range.sorted_cursors().map(|c| c.rcursor);
    let mut shapes = Vec::new();
    for (n, row) in block.galley.rows.iter().enumerate() {
        if n < from.row || n > to.row {
            continue;
        }
        let left = if n == from.row {
            row.x_offset(from.column)
        } else {
            row.rect.left()
        };
        let right = if n == to.row {
            row.x_offset(to.column)
        } else {
            row.rect.right()
                + if row.ends_with_newline {
                    row.height() / 2.0
                } else {
                    0.0
                }
        };
        if right <= left {
            continue;
        }
        let rect = Rect::from_min_max(
            egui::pos2(left, row.min_y()),
            egui::pos2(right, row.max_y()),
        )
        .translate(block.pos.to_vec2());
        let rect = rect.intersect(block.clip);
        if rect.is_positive() {
            shapes.push(Shape::rect_filled(rect, 0.0, color));
        }
    }
    shapes
}

fn slice_chars(text: &str, range: Range<usize>) -> String {
    text.chars()
        .skip(range.start)
        .take(range.end.saturating_sub(range.start))
        .collect()
}

fn join_piece(out: &mut String, piece: &str, same_line: bool) {
    if piece.is_empty() {
        return;
    }
    if !out.is_empty() && !same_line && !out.ends_with('\n') {
        out.push('\n');
    }
    out.push_str(piece);
}

fn selected_text(
    blocks: &[TextBlock],
    start_block: usize,
    start_index: usize,
    end_block: usize,
    end_index: usize,
) -> String {
    let mut out = String::new();
    let mut previous: Option<(u64, Option<u64>, Rect)> = None;
    for (i, block) in blocks.iter().enumerate() {
        let Some(range) = block_range(i, start_block, start_index, end_block, end_index, block)
        else {
            continue;
        };
        let piece = slice_chars(block.galley.text(), range);
        if piece.is_empty() {
            continue;
        }
        let rect = block.rect();
        let same_line = previous.is_some_and(|(group, line, last)| {
            group == block.group
                && ((line.is_some() && line == block.line)
                    || (last.top() < rect.bottom() - 0.5 && rect.top() < last.bottom() - 0.5))
        });
        join_piece(&mut out, &piece, same_line);
        previous = Some((block.group, block.line, rect));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_are_selected_whole() {
        let text = "hello world";
        assert_eq!(word_bounds(text, 0), 0..5);
        assert_eq!(word_bounds(text, 3), 0..5);
        assert_eq!(word_bounds(text, 5), 0..5);
        assert_eq!(word_bounds(text, 6), 6..11);
        assert_eq!(word_bounds(text, 11), 6..11);
        // Accents are part of the word, punctuation stays together.
        let accents = "héllo wörld";
        assert_eq!(word_bounds(accents, 2), 0..5);
        assert_eq!(word_bounds(accents, 8), 6..11);
        let marks = "hi!! there";
        assert_eq!(word_bounds(marks, 3), 2..4);
        assert_eq!(word_bounds("", 0), 0..0);
    }

    #[test]
    fn lines_are_selected_whole() {
        let text = "one\ntwo\nthree";
        assert_eq!(line_bounds(text, 0), 0..3);
        assert_eq!(line_bounds(text, 2), 0..3);
        assert_eq!(line_bounds(text, 3), 0..3);
        assert_eq!(line_bounds(text, 4), 4..7);
        assert_eq!(line_bounds(text, 8), 8..13);
        assert_eq!(line_bounds(text, 13), 8..13);
        assert_eq!(line_bounds("", 0), 0..0);
    }

    #[test]
    fn clicks_count_up_to_three() {
        let at = egui::pos2(10.0, 10.0);
        assert_eq!(next_click_count(None, 0.0, at), 1);
        assert_eq!(next_click_count(Some((0.0, at, 1)), 0.1, at), 2);
        assert_eq!(next_click_count(Some((0.1, at, 2)), 0.2, at), 3);
        // A fourth click is a new single click.
        assert_eq!(next_click_count(Some((0.2, at, 3)), 0.3, at), 1);
        // Too slow or too far apart.
        assert_eq!(next_click_count(Some((0.0, at, 1)), 0.5, at), 1);
        assert_eq!(
            next_click_count(Some((0.0, at, 1)), 0.1, egui::pos2(30.0, 10.0)),
            1
        );
    }

    #[test]
    fn copies_keep_same_line_pieces_together() {
        let mut out = String::new();
        join_piece(&mut out, "hello ", true);
        join_piece(&mut out, "world", true);
        assert_eq!(out, "hello world");
        join_piece(&mut out, "next line", false);
        assert_eq!(out, "hello world\nnext line");
        // (A line already ending in a break doesn't get another one.)
        let mut out = String::from("one\n");
        join_piece(&mut out, "two", false);
        assert_eq!(out, "one\ntwo");
        assert_eq!(slice_chars("héllo", 1..4), "éll");
    }
}
