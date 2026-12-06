//! The file list in the window: columns, rows, statuses, moving
//! and removing rows, the tallies.
//!
//! The list is a table that keeps no text of its own: it knows how many
//! rows there are and which are selected, and asks for the cells in view
//! when it draws — each from its entry as it is then. So nothing is put up
//! row by row: 10 000 files cost the same to show as 30, and a changed file
//! needs only a redraw. Cell texts are worked out through an injected
//! `measure`, so they are tested without a window.

use super::*;

use std::ops::RangeInclusive;
use std::path::Path;

use fltk::enums::Cursor;
use fltk::table::{TableContext, TableRow, TableRowSelectFlag, TableRowSelectMode};
use qpdf_desk::core::filelist::{display_name, format_size, Check};
use qpdf_desk::core::outcome::{self, Verdict};
use qpdf_desk::core::qpdf::RELEASES;

/// Breathing room added to a measured column.
const CELL_PAD: i32 = 14;
/// Never squeeze the name column below this.
const MIN_NAME_W: i32 = 90;
/// Blank space kept between the row number and the file name.
const NUMBER_GAP: i32 = 10;
/// A cell's text starts this far in from its column's edge.
const TEXT_INSET: i32 = 3;
/// The columns: number, name, pages, size, lock, status.
const COLUMNS: usize = 6;

/// The lock column: an open password is needed / encrypted, but opens
/// without one (restrictions only).
const LOCK_PASSWORD: &str = "🔒";
const LOCK_RESTRICTED: &str = "🔓";

/// The full story of one file for the status line.
pub(super) fn entry_details(entry: &Entry) -> String {
    let name = display_name(&entry.path);
    if let Some(report) = entry.check_report() {
        // Its first word of trouble, in QPDF's words; Info shows them all.
        let trouble = report.details.iter().find(|line| outcome::is_warning(line) || line.starts_with("qpdf: "));
        return match trouble {
            Some(line) => t!(DetailsCheckTrouble, name = name, health = report.health(), line = line),
            None => t!(DetailsCheck, name = name, health = report.health()),
        };
    }
    match &entry.status {
        Status::Finished(done) => {
            let mut text = t!(DetailsStatus, name = name, status = done.verdict.status());
            if let Some(output) = &done.output {
                text.push_str(&format!(" → {}", display_name(output)));
            }
            if let Verdict::Unflattened(_) = done.verdict {
                text = format!("{text} — {}", t!(DetailsUnflattened));
            }
            // The first warning in QPDF's words, as a check shows it.
            let mut warnings = done.details.iter().filter(|line| outcome::is_warning(line));
            if let Some(first) = warnings.next() {
                text = format!("{text} · {}: {first}", tn!(DetailsWarnings, 1 + warnings.count()));
            }
            text
        }
        _ => {
            let (status, _) = status_text(entry);
            if status.is_empty() {
                name
            } else {
                t!(DetailsStatus, name = name, status = status)
            }
        }
    }
}

/// Which way to move the selected rows.
#[derive(Clone, Copy)]
pub(super) enum Move {
    Up,
    Down,
    Top,
    Bottom,
}

pub(super) fn move_selected(state: &SharedState, widgets: &mut Widgets, step: Move) {
    let mut st = state.borrow_mut();
    if st.batch.is_some() {
        return;
    }
    let selected = selected(&widgets.list, st.list.len());
    if selected.is_empty() {
        return;
    }
    let moved = match step {
        Move::Up => st.list.move_up(&selected),
        Move::Down => st.list.move_down(&selected),
        Move::Top => st.list.move_to_edge(&selected, true),
        Move::Bottom => st.list.move_to_edge(&selected, false),
    };
    let first = moved.first().copied();
    (st.focus, st.anchor) = (first, first);
    select_only(&mut widgets.list, moved);
    if let Some(first) = first {
        show_row(&mut widgets.list, first);
    }
    widgets.list.redraw();
}

/// Sort the list by name; not while a batch runs.
pub(super) fn sort_list(state: &SharedState, widgets: &mut Widgets) {
    let mut st = state.borrow_mut();
    if st.batch.is_some() {
        return;
    }
    // The selection was of files that move.
    widgets.list.select_all_rows(TableRowSelectFlag::Deselect);
    (st.focus, st.anchor) = (None, None);
    st.list.sort_by_name();
    widgets.list.redraw();
}

/// Remove the selected rows; not while a batch runs.
pub(super) fn remove_selected(state: &SharedState, widgets: &mut Widgets) {
    let mut st = state.borrow_mut();
    if st.batch.is_some() {
        return;
    }
    let selected = selected(&widgets.list, st.list.len());
    if selected.is_empty() {
        return;
    }
    let removed = st.list.remove(&selected);
    if let Some(prober) = &st.prober {
        prober.forget(&removed);
    }
    // Only selected rows went: none is left selected.
    widgets.list.select_all_rows(TableRowSelectFlag::Deselect);
    (st.focus, st.anchor, st.hover) = (None, None, None);
    let names = widest_name(st.list.entries().iter().map(|entry| &entry.path));
    fit_list(&mut st, widgets, names);
    update_controls(&st, widgets);
    show_status(&st, widgets, &idle_status(&st));
}

/// The table under its frame, the file list: its header names the columns
/// once the list has rows ([`fit_list`]), so the frame never moves.
pub(super) fn framed_list() -> (Flex, TableRow) {
    let mut frame = Flex::default().column();
    frame.set_frame(FrameType::DownBox);
    frame.set_color(Color::Background2);
    frame.set_margin(LIST_INSET);
    let mut list = TableRow::default();
    list.set_type(TableRowSelectMode::Multi);
    list.set_frame(FrameType::NoBox);
    list.set_table_frame(FrameType::NoBox);
    list.set_color(Color::Background2);
    list.set_cols(COLUMNS as i32);
    list.set_col_resize(false);
    list.set_row_header(false);
    list.set_col_header(false);
    list.set_selection_color(theme().selection);
    // Without one, FLTK's default callback queues the widget at every click.
    list.set_callback(|_| {});
    // Keys are the list's own (`list_key`) before the table's: its arrows
    // move a cell cursor, not the selection.
    list.super_handle_first(false);
    list.end();
    frame.end();
    (frame, list)
}

/// Space between the list's rounded frame and what it holds: 1 px cut into
/// the corners' outline.
const LIST_INSET: i32 = 2;

/// Height of the header that names the columns.
fn head_h() -> i32 {
    draw::set_font(Font::Helvetica, LIST_TEXT);
    draw::height() + 8
}

/// Draw the list's cells from the entries as they are — only those in view.
pub(super) fn draw_list(list: &TableRow, state: &SharedState) {
    let state = state.clone();
    list.clone().draw_cell(move |list, context, row, column, x, y, w, h| {
        // Being changed now (a dialog's loop drew the window): drawn once it
        // is not — asked once per drawing, which always starts with StartPage.
        let Ok(st) = state.try_borrow() else {
            if context == TableContext::StartPage {
                let mut list = list.clone();
                app::add_timeout3(0.0, move |_| list.redraw());
            }
            return;
        };
        match context {
            TableContext::ColHeader => draw_head(column as usize, x, y, w, h),
            TableContext::Cell => draw_row_cell(&st, list, row as usize, column as usize, (x, y, w, h)),
            TableContext::EndPage => draw_over(&st, list, (x, y, w, h)),
            _ => {}
        }
    });
}

/// `text` in a cell at `x, y` of `w`×`h`, [`TEXT_INSET`] from its left edge
/// or its right one, centred up and down — drawn as it is: an `@` stays an `@`.
fn draw_text_in(text: &str, (x, y, w, h): (i32, i32, i32, i32), right: bool) {
    let left = if right { x + w - TEXT_INSET - list_width(text) } else { x + TEXT_INSET };
    draw::push_clip(x, y, w, h);
    draw::draw_text(text, left, y + (h + draw::height()) / 2 - draw::descent());
    draw::pop_clip();
}

/// A header cell: its title, muted, numbers' titles over numbers.
fn draw_head(column: usize, x: i32, y: i32, w: i32, h: i32) {
    let pal = theme();
    let titles = [("", false), (t!(ListHeadName), false), (t!(ListHeadPages), true), (t!(ListHeadSize), true), ("", false), (t!(ListHeadStatus), false)];
    draw::draw_rect_fill(x, y, w, h, Color::Background2);
    if let Some(&(title, right)) = titles.get(column) {
        draw::set_font(Font::Helvetica, LIST_TEXT);
        draw::set_draw_color(Color::from_rgbi(pal.muted));
        draw_text_in(title, (x, y, w, h), right);
    }
    draw::set_draw_color(pal.box_border);
    draw::draw_xyline(x, y + h - 1, x + w - 1);
}

/// One cell of a row: the selection or the pointer behind it, its text in
/// its tone.
fn draw_row_cell(st: &State, list: &mut TableRow, row: usize, column: usize, cell: (i32, i32, i32, i32)) {
    let Some(entry) = st.list.entries().get(row) else { return };
    let pal = theme();
    let background = if list.row_selected(row as i32) {
        pal.selection
    } else if st.hover == Some(row) {
        Color::from_rgbi(pal.hover_bg)
    } else {
        Color::Background2
    };
    let (x, y, w, h) = cell;
    draw::draw_rect_fill(x, y, w, h, background);
    let (text, tone, right) = cell_of(column, row + 1, entry, st.cols.name_text, st.cols.status_text, list_width);
    draw::set_font(Font::Helvetica, LIST_TEXT);
    draw::set_draw_color(tone_color(tone, &pal).map_or(Color::Foreground, Color::from_rgbi));
    draw_text_in(&text, cell, right);
}

/// Over the cells: what an empty list says — where the eye goes first — or
/// the focus around the row the keys are on.
fn draw_over(st: &State, list: &TableRow, (x, y, w, h): (i32, i32, i32, i32)) {
    draw::push_clip(x, y, w, h);
    st.qpdf_link.set(None);
    if st.list.is_empty() {
        let pal = theme();
        // Line `line` (from 0) centred, from the second row down; its box.
        let line_at = |line: i32, text: &str, font: Font, color: u32| {
            draw::set_font(font, LIST_TEXT);
            draw::set_draw_color(Color::from_rgbi(color));
            let text_w = width(text);
            let (left, top) = (x + (w - text_w) / 2, y + st.cols.row_h * (line + 1));
            let baseline = top + (st.cols.row_h + draw::height()) / 2 - draw::descent();
            draw::draw_text(text, left, baseline);
            (left, top, text_w, baseline)
        };
        // No usable QPDF, and where to get it; else an inviting drop zone
        // instead of a blank void.
        if let Some(problem) = &st.qpdf_problem {
            line_at(0, problem, Font::HelveticaBold, pal.failed);
            let (left, top, text_w, baseline) = line_at(1, t!(QpdfDownload), Font::Helvetica, pal.accent);
            draw::draw_line(left, baseline + 1, left + text_w, baseline + 1);
            st.qpdf_link.set(Some((left, top, text_w, st.cols.row_h)));
        } else {
            line_at(0, t!(ListEmptyDrag), Font::Helvetica, pal.muted);
            line_at(1, t!(ListEmptyFolder), Font::Helvetica, pal.muted);
        }
    } else if let Some(row) = st.focus.filter(|_| list.has_focus()) {
        if let Some((_, row_y, _, row_h)) = list.find_cell(TableContext::Cell, row as i32, 0) {
            draw::set_draw_color(Color::Foreground);
            draw::draw_focus_rect(x, row_y, w, row_h);
        }
    }
    draw::pop_clip();
}

/// Zero-based indices of the selected rows of the file list.
pub(super) fn selected(list: &TableRow, rows: usize) -> Vec<usize> {
    let mut list = list.clone();
    (0..rows).filter(|&i| list.row_selected(i as i32)).collect()
}

/// Select exactly `rows`.
pub(super) fn select_only(list: &mut TableRow, rows: impl IntoIterator<Item = usize>) {
    list.select_all_rows(TableRowSelectFlag::Deselect);
    for row in rows {
        let _ = list.select_row(row as i32, TableRowSelectFlag::Select);
    }
}

/// Redraw the list when one of `rows` (changed) is in view; one out of view
/// shows as it is when scrolled to. A redraw draws every row in view (about
/// 3 ms): every probe result of 10 000 files redrawing it kept the window
/// busy most of the time (measured).
pub(super) fn redraw_rows(list: &mut TableRow, rows: &[usize]) {
    let (top, bottom, _, _) = list.visible_cells();
    if rows.iter().any(|&row| (top..=bottom).contains(&(row as i32))) {
        list.redraw();
    }
}

/// Scroll so `row` is in view.
fn show_row(list: &mut TableRow, row: usize) {
    let (top, bottom, _, _) = list.visible_cells();
    let row = row as i32;
    if row < top {
        list.set_row_position(row);
    } else if row >= bottom {
        list.set_row_position(row + 1 - (bottom - top).max(1));
    }
}

/// Dev builds (`QD_TOOL=scroll`): scroll a page of 30 rows down; whether
/// the list moved.
#[cfg(debug_assertions)]
pub(super) fn scroll_page(list: &mut TableRow) -> bool {
    let before = list.scrollbar().value();
    let (top, _, _, _) = list.visible_cells();
    list.set_row_position(top + 30);
    list.scrollbar().value() != before
}

/// What the list does with an event before the table: the pointer's row
/// under a tint, a click, the keys. `true` when it took it.
pub(super) fn list_event(state: &SharedState, widgets: &mut Widgets, event: Event) -> bool {
    match event {
        Event::Focus | Event::Unfocus => {
            widgets.list.redraw();
            true
        }
        Event::Push if on_qpdf_link(state) => {
            let _ = fltk::utils::open_uri(RELEASES);
            true
        }
        // The table selects; the keys go on from the row clicked.
        Event::Push => {
            let _ = widgets.list.take_focus();
            if let (Some(row), Ok(mut st)) = (hovered_row(&widgets.list), state.try_borrow_mut()) {
                (st.focus, st.anchor) = (Some(row), Some(row));
            }
            false
        }
        // The selection is made by now; a double-click shows the result in
        // Explorer.
        Event::Released => {
            if app::event_clicks() {
                reveal_row(state, &widgets.list);
            }
            selection_changed(state, widgets);
            false
        }
        // Returning true for Enter keeps Move events coming.
        Event::Enter | Event::Move => {
            update_hover(state, widgets, true);
            link_cursor(state, widgets, on_qpdf_link(state));
            true
        }
        Event::Leave => {
            update_hover(state, widgets, false);
            link_cursor(state, widgets, false);
            true
        }
        Event::KeyDown => list_key(state, widgets),
        _ => false,
    }
}

/// The keys of the list: Delete removes, Enter shows Info, Ctrl+↑/↓ move
/// the selection and Ctrl+Home/End to the top or bottom, Ctrl+A selects
/// all; ↑ ↓ Page Up/Down Home End go from row to row (with Shift, selecting
/// the rows on the way), Space selects or deselects the row the keys are on.
fn list_key(state: &SharedState, widgets: &mut Widgets) -> bool {
    let key = app::event_key();
    if key == Key::Delete {
        remove_selected(state, widgets);
        return true;
    }
    if matches!(key, Key::Enter | Key::KPEnter) {
        open_info(state, widgets);
        return true;
    }
    if app::is_event_ctrl() {
        let step = match key {
            Key::Up => Move::Up,
            Key::Down => Move::Down,
            Key::Home => Move::Top,
            Key::End => Move::Bottom,
            k if k == Key::from_char('a') => {
                widgets.list.select_all_rows(TableRowSelectFlag::Select);
                selection_changed(state, widgets);
                return true;
            }
            _ => return false,
        };
        move_selected(state, widgets, step);
        return true;
    }
    {
        let Ok(mut st) = state.try_borrow_mut() else { return true };
        let Some(last) = st.list.len().checked_sub(1) else { return false };
        let (top, bottom, _, _) = widgets.list.visible_cells();
        let page = (bottom - top).max(1) as usize;
        let from = st.focus.unwrap_or(0).min(last);
        let to = if key == Key::from_char(' ') {
            let flag = if widgets.list.row_selected(from as i32) { TableRowSelectFlag::Deselect } else { TableRowSelectFlag::Select };
            let _ = widgets.list.select_row(from as i32, flag);
            (st.focus, st.anchor) = (Some(from), Some(from));
            from
        } else {
            let Some(to) = row_after(key, from, last, page) else { return false };
            let anchor = st.anchor.filter(|_| app::is_event_shift()).unwrap_or(to);
            select_only(&mut widgets.list, key_selection(anchor, to));
            (st.focus, st.anchor) = (Some(to), Some(anchor));
            to
        };
        show_row(&mut widgets.list, to);
        widgets.list.redraw();
    }
    selection_changed(state, widgets);
    true
}

/// The row `key` moves to from row `from` of rows `0..=last`, `page` rows a
/// page; `None` for a key that does not move.
fn row_after(key: Key, from: usize, last: usize, page: usize) -> Option<usize> {
    Some(match key {
        Key::Up => from.saturating_sub(1),
        Key::Down => (from + 1).min(last),
        Key::PageUp => from.saturating_sub(page),
        Key::PageDown => (from + page).min(last),
        Key::Home => 0,
        Key::End => last,
        _ => return None,
    })
}

/// The rows a move selects: from where a Shift selection started (`anchor`,
/// the row itself without Shift) to the row `to`, either way.
fn key_selection(anchor: usize, to: usize) -> RangeInclusive<usize> {
    anchor.min(to)..=anchor.max(to)
}

/// Selecting a single row shows its full status in the status line — the
/// cell may be cut short.
fn selection_changed(state: &SharedState, widgets: &mut Widgets) {
    let Ok(st) = state.try_borrow() else { return };
    if let [index] = selected(&widgets.list, st.list.len())[..] {
        if let Some(entry) = st.list.entries().get(index) {
            show_status(&st, widgets, &entry_details(entry));
        }
    }
}

/// Open Explorer on the result of the row under the pointer, or on the file
/// itself when it has no result yet. Not below the last row.
pub(super) fn reveal_row(state: &SharedState, list: &TableRow) {
    let path = {
        let st = state.borrow();
        hovered_row(list).and_then(|i| st.list.entries().get(i)).map(|entry| match &entry.status {
            Status::Finished(done) => done.output.clone().unwrap_or_else(|| entry.path.clone()),
            _ => entry.path.clone(),
        })
    };
    if let Some(path) = path {
        reveal_in_explorer(&path);
    }
}

/// Open Windows Explorer on `path`'s folder with `path` selected. Best-effort.
///
/// Explorer is named by its full path: a bare `explorer.exe` is looked up in
/// the app's own folder FIRST, so an `explorer.exe` lying next to a portable
/// copy in Downloads would run instead (measured in MediaFileValid).
pub(super) fn reveal_in_explorer(path: &Path) {
    use std::os::windows::process::CommandExt;
    let _ = std::process::Command::new(platform::windows_dir().join("explorer.exe"))
        .raw_arg(format!("/select,\"{}\"", path.display()))
        .spawn();
}

/// Widths of the columns that do not depend on the window, measured once.
#[derive(Clone, Copy)]
pub(super) struct FixedColumns {
    /// The name's and the status's least: they share what the others leave.
    name: i32,
    pages: i32,
    size: i32,
    lock: i32,
    status: i32,
}

impl FixedColumns {
    pub(super) fn measure() -> FixedColumns {
        Self::measure_with(list_width)
    }

    /// Each column is as wide as the widest thing it shows and its header,
    /// plus padding; a status longer than the status column is cut with `…`
    /// (the whole of it shows in the status line when the row is selected).
    fn measure_with(measure: impl Fn(&str) -> i32) -> FixedColumns {
        let widest = |samples: &[String]| samples.iter().map(|s| measure(s)).max().unwrap_or(0) + CELL_PAD;
        // The longest `format_size` texts below 1 TB (its tests keep them at
        // seven characters in English; digits are equally wide).
        let mut sizes = [1023, 1023 << 10, (99 << 20) / 10, 1023 << 20, (99 << 30) / 10].map(format_size).to_vec();
        sizes.push(t!(ListHeadSize).into());
        let mut statuses = status_samples();
        statuses.push(t!(ListHeadStatus).into());
        FixedColumns {
            name: widest(&[t!(ListHeadName).into()]).max(MIN_NAME_W),
            pages: widest(&["99999".into(), t!(ListHeadPages).into()]),
            size: widest(&sizes),
            lock: widest(&[LOCK_PASSWORD.into(), LOCK_RESTRICTED.into()]),
            status: widest(&statuses),
        }
    }
}

/// The statuses of a run as it goes and as it mostly ends, in the language
/// shown, from the code that shows them: the status column is never cut
/// below them. The rest — a failure's sentence, a check's, "not smaller" —
/// gets what the names leave.
fn status_samples() -> Vec<String> {
    let ends = [Verdict::Done, Verdict::DoneWithWarnings, Verdict::Unflattened(10), Verdict::PasswordRequired, Verdict::Cancelled];
    let mut samples: Vec<String> = ends.iter().map(Verdict::status).collect();
    samples.extend([t!(StatusWorkingPercent, percent = 100), t!(StatusWorking).into(), t!(StatusWaiting).into(), t!(StatusWaitingCheck).into(), t!(StatusCheckRunning).into()]);
    samples
}

/// Column geometry for the current list.
#[derive(Clone, Copy)]
pub(super) struct Columns {
    num: i32,
    name: i32,
    status: i32,
    /// Pixels a name may occupy: the column minus a gap before the next one.
    name_text: i32,
    /// Pixels a status may occupy.
    status_text: i32,
    /// The widest name the columns were laid out for.
    pub(super) names: i32,
    fixed: FixedColumns,
    /// Height of one row in the list font.
    row_h: i32,
}

/// Lay out the columns for `rows` entries, the widest of their names
/// `names` pixels, inside the list's width: the `#` column follows the
/// digit count, the fixed columns their measured widths, the name and the
/// status share the rest ([`split`]). The vertical scrollbar is only
/// subtracted once the list actually scrolls.
pub(super) fn columns(list: &TableRow, rows: usize, fixed: FixedColumns, names: i32) -> Columns {
    draw::set_font(Font::Helvetica, LIST_TEXT);
    let row_h = draw::height().max(1);
    let head = if rows > 0 { head_h() } else { 0 };
    let visible_rows = ((list.h() - head) / row_h).max(1) as usize;
    let scrollbar = if rows > visible_rows {
        let size = list.scrollbar_size();
        if size > 0 { size } else { app::scrollbar_size() }
    } else {
        0
    };
    let num = number_column_w_with(number_digits(rows), list_width);
    let room = list.w() - scrollbar - num - fixed.pages - fixed.size - fixed.lock;
    let (name, status) = split(room, names, fixed);
    Columns { num, name, status, name_text: (name - CELL_PAD).max(24), status_text: (status - CELL_PAD).max(0), names, fixed, row_h }
}

/// The name's and the status's columns out of `room` pixels: the name as
/// wide as the widest name needs, as long as the status keeps its least; the
/// status the rest — before a run it is empty, and long names were cut while
/// it held room for its longest text.
fn split(room: i32, names: i32, fixed: FixedColumns) -> (i32, i32) {
    let name = (names + CELL_PAD).min(room - fixed.status).max(fixed.name);
    (name, room - name)
}

/// The list's rows and header for the entries it has now, its columns for
/// the rows to come too ([`State::rows_ahead`]), the widest name `names`
/// pixels.
pub(super) fn fit_list(st: &mut State, widgets: &mut Widgets, names: i32) {
    let list = &mut widgets.list;
    let rows = st.list.len();
    st.cols = columns(list, st.rows_ahead(), st.cols.fixed, names);
    // The row height on one row, which the rows added take: FLTK sets it on
    // all rows one by one, laying the table out after each — 10 000 rows
    // kept the window busy 300 ms (measured).
    if list.row_height(0) != st.cols.row_h {
        list.set_rows(1);
        list.set_row_height_all(st.cols.row_h);
        list.set_col_header_height(head_h());
    }
    list.set_col_header(rows > 0);
    list.set_rows(rows as i32);
    set_columns(list, st.cols);
    list.redraw();
}

/// [`columns`] for a new size of the list: the names are as they were.
pub(super) fn resized(list: &TableRow, st: &State) -> Columns {
    columns(list, st.rows_ahead(), st.cols.fixed, st.cols.names)
}

/// The widest of the names of `paths`.
pub(super) fn widest_name<'a>(paths: impl Iterator<Item = &'a PathBuf>) -> i32 {
    paths.map(|path| list_width(&display_name(path))).max().unwrap_or(0)
}

/// Width of `text` in the list font, in whole pixels: the sum of its
/// characters' widths, each asked of FLTK once. FLTK asks Windows anew for
/// every text longer than one character — measuring 10 000 names for the
/// widest kept the window busy 66 ms (measured); the sum is a pixel from it
/// at most (tested), well inside a cell's padding.
fn list_width(text: &str) -> i32 {
    CHAR_WIDTHS.with_borrow_mut(|widths| text.chars().map(|c| widths.of(c)).sum::<f64>()).ceil() as i32
}

/// Widths of single characters in the list font, measured once each.
struct CharWidths {
    ascii: [f64; 128],
    other: HashMap<char, f64>,
}

impl CharWidths {
    fn of(&mut self, c: char) -> f64 {
        let measure = || {
            draw::set_font(Font::Helvetica, LIST_TEXT);
            draw::width(c.encode_utf8(&mut [0; 4]))
        };
        match self.ascii.get_mut(c as usize) {
            Some(known) if *known >= 0.0 => *known,
            Some(unknown) => {
                *unknown = measure();
                *unknown
            }
            None => *self.other.entry(c).or_insert_with(measure),
        }
    }
}

thread_local! {
    static CHAR_WIDTHS: RefCell<CharWidths> = RefCell::new(CharWidths { ascii: [-1.0; 128], other: HashMap::new() });
}

pub(super) fn set_columns(list: &mut TableRow, cols: Columns) {
    for (column, width) in [cols.num, cols.name, cols.fixed.pages, cols.fixed.size, cols.fixed.lock, cols.status].into_iter().enumerate() {
        list.set_col_width(column as i32, width.max(0));
    }
}

/// Digits in the largest row number (list length), minimum 1.
fn number_digits(count: usize) -> usize {
    count.max(1).to_string().len()
}

/// Width of the `#` column: the widest number it will hold plus a gap.
fn number_column_w_with(digits: usize, measure: impl Fn(&str) -> i32) -> i32 {
    // "8" is the widest digit in practice; the row label is "<number>.".
    measure(&format!("{}.", "8".repeat(digits))) + NUMBER_GAP
}

/// Whether the pointer is on the link to QPDF's releases an empty list
/// shows when there is no usable QPDF.
fn on_qpdf_link(state: &SharedState) -> bool {
    let link = state.try_borrow().ok().and_then(|st| st.qpdf_link.get());
    link.is_some_and(|(x, y, w, h)| (x..x + w).contains(&app::event_x()) && (y..y + h).contains(&app::event_y()))
}

/// A hand over that link, the arrow elsewhere — only while it is shown, so
/// no other cursor is touched.
fn link_cursor(state: &SharedState, widgets: &mut Widgets, on_link: bool) {
    if state.try_borrow().is_ok_and(|st| st.qpdf_link.get().is_some()) {
        widgets.win.set_cursor(if on_link { Cursor::Hand } else { Cursor::Default });
    }
}

/// Zero-based index of the row under the mouse pointer, if any.
fn hovered_row(list: &TableRow) -> Option<usize> {
    match list.cursor2rowcol()? {
        (TableContext::Cell, row, _, _) => usize::try_from(row).ok(),
        _ => None,
    }
}

/// Move the hover tint to the row under the pointer.
pub(super) fn update_hover(state: &SharedState, widgets: &mut Widgets, pointer_inside: bool) {
    let Ok(mut st) = state.try_borrow_mut() else { return };
    let row = pointer_inside.then(|| hovered_row(&widgets.list)).flatten().filter(|&row| row < st.list.len());
    if st.hover == row {
        return; // this runs on every mouse move
    }
    st.hover = row;
    widgets.list.redraw();
}

/// How a status reads at a glance.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tone {
    Plain,
    Muted,
    Done,
    Warning,
    Failed,
    Accent,
}

/// The colour of `tone`; `None` for the text's own.
fn tone_color(tone: Tone, pal: &Palette) -> Option<u32> {
    match tone {
        Tone::Plain => None,
        Tone::Muted => Some(pal.muted),
        Tone::Done => Some(pal.done),
        Tone::Warning => Some(pal.warning),
        Tone::Failed => Some(pal.failed),
        Tone::Accent => Some(pal.accent),
    }
}

/// The status column's text for an entry, and its tone — the single
/// source of those strings.
fn status_text(entry: &Entry) -> (String, Tone) {
    let fixed = |text: &str, tone| (text.to_string(), tone);
    // A Check is the latest thing done to the file until a batch takes it.
    match &entry.check {
        Some(Check::Waiting) => return fixed(t!(StatusWaitingCheck), Tone::Muted),
        Some(Check::Running) => return fixed(t!(StatusCheckRunning), Tone::Plain),
        Some(Check::Done(report)) => return (t!(StatusCheck, health = report.health()), tone(&report.verdict)),
        None => {}
    }
    match &entry.status {
        // Before any batch the probe speaks.
        Status::Idle => match &entry.probe {
            Probe::Pending | Probe::Ready { .. } => match &entry.range {
                Some(range) => (t!(StatusOwnPages, pages = range.text()), Tone::Muted),
                None => fixed("", Tone::Plain),
            },
            Probe::NeedsPassword => (Verdict::PasswordRequired.status(), Tone::Accent),
            Probe::Failed(failure) => fixed(failure.sentence(), Tone::Failed),
        },
        Status::Waiting => fixed(t!(StatusWaiting), Tone::Muted),
        Status::Working(None) => fixed(t!(StatusWorking), Tone::Plain),
        Status::Working(Some(percent)) => (t!(StatusWorkingPercent, percent = percent), Tone::Plain),
        Status::Finished(done) => (done.verdict.status(), tone(&done.verdict)),
    }
}

/// How a verdict — of the job or of a Check — reads at a glance.
fn tone(verdict: &Verdict) -> Tone {
    match verdict {
        Verdict::Done | Verdict::NotSmaller => Tone::Done,
        Verdict::DoneWithWarnings | Verdict::Unflattened(_) => Tone::Warning,
        Verdict::PasswordRequired => Tone::Accent,
        Verdict::Cancelled => Tone::Muted,
        Verdict::Failed(_) => Tone::Failed,
    }
}

/// "Done 6 · Warnings 1 · Failed 1" — the counters of the bottom row, from
/// the finished files; empty when nothing has finished.
pub(super) fn tallies_text(entries: &[Entry]) -> String {
    let mut counts = [0usize; 6];
    for entry in entries {
        if let Status::Finished(done) = &entry.status {
            let slot = match done.verdict {
                Verdict::Done => 0,
                Verdict::DoneWithWarnings | Verdict::Unflattened(_) => 1,
                Verdict::NotSmaller => 2,
                Verdict::Failed(_) => 3,
                Verdict::PasswordRequired => 4,
                Verdict::Cancelled => 5,
            };
            counts[slot] += 1;
        }
    }
    let names = [t!(TallyDone), t!(TallyWarnings), t!(TallyNotSmaller), t!(TallyFailed), t!(TallyPassword), t!(TallyCancelled)];
    report::counts_text(names.into_iter().zip(counts).filter(|(_, count)| *count > 0))
}

/// Cell `column` of row `number` (`#`, name, pages, size, lock, status): its
/// text, cut to `name_budget` or `status_budget` pixels, its tone, and
/// whether it is right-aligned. The measurement is injected, so this is
/// testable without an FLTK graphics context.
fn cell_of(column: usize, number: usize, entry: &Entry, name_budget: i32, status_budget: i32, measure: impl Fn(&str) -> i32) -> (String, Tone, bool) {
    // A waiting row is muted as a whole; otherwise only the status speaks.
    let row_tone = if entry.status == Status::Waiting { Tone::Muted } else { Tone::Plain };
    match column {
        0 => (format!("{number}."), row_tone, true),
        1 => (ellipsize_with(&display_name(&entry.path), name_budget, Cut::Middle, &measure), row_tone, false),
        2 => match entry.probe {
            Probe::Pending => ("…".to_string(), Tone::Muted, true),
            Probe::Ready { pages, .. } => (pages.to_string(), row_tone, true),
            Probe::NeedsPassword | Probe::Failed(_) => ("—".to_string(), Tone::Muted, true),
        },
        3 => (format_size(entry.size), row_tone, true),
        4 => {
            let lock = match entry.probe {
                Probe::NeedsPassword => LOCK_PASSWORD,
                Probe::Ready { restricted: true, .. } => LOCK_RESTRICTED,
                _ => "",
            };
            (lock.to_string(), Tone::Plain, false)
        }
        _ => {
            let (status, tone) = status_text(entry);
            let tone = if row_tone == Tone::Muted { row_tone } else { tone };
            (ellipsize_with(&status, status_budget, Cut::End, &measure), tone, false)
        }
    }
}

/// Where [`ellipsize_with`] cuts a text too long for its place.
#[derive(Clone, Copy)]
enum Cut {
    /// A sentence: its start says it.
    End,
    /// A file name: names often differ only at their end (`-1`, a date, a
    /// number), so its start and its end stay.
    Middle,
}

/// Truncate `text` to `max_px` pixels, marking the cut with `…`.
fn ellipsize_with(text: &str, max_px: i32, cut: Cut, measure: impl Fn(&str) -> i32) -> String {
    if measure(text) <= max_px {
        return text.to_string();
    }
    // Byte offsets of each character boundary, so the kept parts are plain slices.
    let bounds: Vec<usize> = text.char_indices().map(|(at, _)| at).chain(std::iter::once(text.len())).collect();
    let chars = bounds.len() - 1;
    // `kept` characters of the text around the ellipsis.
    let cut_to = |kept: usize| {
        let tail = match cut {
            Cut::End => 0,
            Cut::Middle => kept / 2,
        };
        format!("{}…{}", &text[..bounds[kept - tail]], &text[bounds[chars - tail]..])
    };
    // Binary search for the most characters that still fit with the ellipsis.
    let (mut lo, mut hi) = (0usize, chars);
    while lo < hi {
        let mid = lo + (hi - lo).div_ceil(2);
        if measure(&cut_to(mid)) <= max_px {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    cut_to(lo)
}

#[cfg(test)]
mod tests {
    use super::*;
    use qpdf_desk::core::filelist::Candidate;
    use qpdf_desk::core::outcome::Failure;
    use qpdf_desk::core::output::Produced;

    /// Fake text measurement: every character is 10 px wide.
    fn measure(text: &str) -> i32 {
        text.chars().count() as i32 * 10
    }
    const WIDE: i32 = 10_000;

    /// A list holding one file in the given probe and status state.
    fn one(name: &str, size: u64, probe: Probe, status: Status) -> FileList {
        let mut list = FileList::default();
        list.add(vec![Candidate { path: PathBuf::from(name), key: PathBuf::from(name), size }]);
        let entry = list.entry_mut(0).expect("entry");
        entry.probe = probe;
        entry.status = status;
        list
    }

    fn finished(verdict: Verdict) -> Status {
        Status::Finished(Produced::ended(verdict))
    }

    /// Every cell of the list's one row.
    fn row(list: &FileList) -> Vec<(String, Tone, bool)> {
        (0..COLUMNS).map(|column| cell_of(column, 1, &list.entries()[0], WIDE, WIDE, measure)).collect()
    }

    #[test]
    fn statuses_read_as_shown() {
        let cases = [
            (Probe::Pending, Status::Idle, "", Tone::Plain),
            (Probe::Ready { pages: 3, restricted: false }, Status::Idle, "", Tone::Plain),
            (Probe::NeedsPassword, Status::Idle, "Password required", Tone::Accent),
            (Probe::Failed(Failure::NotPdf), Status::Idle, "Not a PDF file", Tone::Failed),
            (Probe::Pending, Status::Waiting, "Waiting", Tone::Muted),
            (Probe::Pending, Status::Working(None), "Working…", Tone::Plain),
            (Probe::Pending, Status::Working(Some(63)), "Working… 63%", Tone::Plain),
            (Probe::Pending, finished(Verdict::Done), "Done", Tone::Done),
            (Probe::Pending, finished(Verdict::DoneWithWarnings), "Done with warnings", Tone::Warning),
            (Probe::Pending, finished(Verdict::NotSmaller), "Not smaller (kept original)", Tone::Done),
            (Probe::Pending, finished(Verdict::PasswordRequired), "Password required", Tone::Accent),
            (Probe::Pending, finished(Verdict::Cancelled), "Cancelled", Tone::Muted),
            (
                Probe::Pending,
                finished(Verdict::Failed(Failure::Hung)),
                "Failed: QPDF stopped responding",
                Tone::Failed,
            ),
        ];
        for (probe, status, text, tone) in cases {
            let list = one("a.pdf", 1, probe, status);
            assert_eq!(status_text(&list.entries()[0]), (text.to_string(), tone));
        }
    }

    #[test]
    fn a_check_speaks_over_the_status_until_a_batch_takes_the_file() {
        use qpdf_desk::core::inspect::CheckReport;
        let mut list = one("a.pdf", 1, Probe::Ready { pages: 3, restricted: false }, finished(Verdict::Done));
        let entry = list.entry_mut(0).expect("entry");
        entry.range = Some(PageRange::parse("3,1").expect("range"));
        assert_eq!(status_text(entry), ("Done".to_string(), Tone::Done));
        entry.check = Some(Check::Running);
        assert_eq!(status_text(entry), ("Checking…".to_string(), Tone::Plain));
        let report = CheckReport { verdict: Verdict::DoneWithWarnings, details: vec!["WARNING: a.pdf: file is damaged".into()] };
        entry.check = Some(Check::Done(report));
        assert_eq!(status_text(entry), ("Check: Warnings".to_string(), Tone::Warning));
        assert_eq!(entry_details(entry), "a.pdf: Check: Warnings — WARNING: a.pdf: file is damaged");
        entry.check = None;
        entry.status = Status::Idle;
        assert_eq!(status_text(entry), ("Own pages: 3,1".to_string(), Tone::Muted));
    }

    #[test]
    fn the_status_line_says_why_a_result_is_not_simply_done() {
        let done = |verdict, details: &[&str]| {
            let details: Vec<String> = details.iter().map(|line| line.to_string()).collect();
            Status::Finished(Produced { verdict, output: Some(PathBuf::from(r"C:\b.pdf")), details: details.into() })
        };
        let list = one("a.pdf", 1, Probe::Pending, done(Verdict::Unflattened(1), &[]));
        assert_eq!(
            entry_details(&list.entries()[0]),
            "a.pdf: Done, 1 field left → b.pdf — a form field with a value but no look of its own cannot be flattened: it stays on the page"
        );
        let warned = done(Verdict::DoneWithWarnings, &["checking b.pdf", "WARNING: b.pdf: keys are not sorted", "WARNING: b.pdf: two"]);
        let list = one("a.pdf", 1, Probe::Pending, warned);
        assert_eq!(entry_details(&list.entries()[0]), "a.pdf: Done with warnings → b.pdf · 2 warnings from QPDF: WARNING: b.pdf: keys are not sorted");
    }

    #[test]
    fn a_done_row_has_every_column() {
        let list = one("umowa@2026.pdf", 412 * 1024, Probe::Ready { pages: 6, restricted: false }, finished(Verdict::Done));
        let cell = |text: &str, tone, right| (text.to_string(), tone, right);
        assert_eq!(
            row(&list),
            [
                cell("1.", Tone::Plain, true),
                cell("umowa@2026.pdf", Tone::Plain, false),
                cell("6", Tone::Plain, true),
                cell("412 KB", Tone::Plain, true),
                cell("", Tone::Plain, false),
                cell("Done", Tone::Done, false),
            ],
            "an `@` in the name is kept as it is"
        );
    }

    #[test]
    fn probe_results_fill_the_pages_and_lock_columns() {
        let pending = one("a.pdf", 10, Probe::Pending, Status::Idle);
        assert_eq!(row(&pending)[2], ("…".to_string(), Tone::Muted, true));
        let locked = one("a.pdf", 10, Probe::NeedsPassword, Status::Idle);
        assert_eq!(row(&locked)[2], ("—".to_string(), Tone::Muted, true));
        assert_eq!(row(&locked)[4].0, LOCK_PASSWORD);
        let restricted = one("a.pdf", 10, Probe::Ready { pages: 2, restricted: true }, Status::Idle);
        assert_eq!(row(&restricted)[4].0, LOCK_RESTRICTED);
    }

    #[test]
    fn a_waiting_row_is_muted_as_a_whole() {
        let list = one("a.pdf", 10, Probe::Ready { pages: 1, restricted: false }, Status::Waiting);
        // Every cell with text is muted (the empty lock cell has no colour).
        for (text, tone, _) in row(&list).into_iter().filter(|(text, ..)| !text.is_empty()) {
            assert_eq!(tone, Tone::Muted, "{text}");
        }
    }

    #[test]
    fn long_failure_sentences_are_cut_to_the_column() {
        let list = one("a.pdf", 10, Probe::Pending, finished(Verdict::Failed(Failure::AccessDenied)));
        let (status, ..) = cell_of(5, 1, &list.entries()[0], WIDE, 100, measure);
        assert_eq!(status, "Failed: A…", "10 characters of 10 px, the ellipsis included");
    }

    #[test]
    fn the_status_column_never_cuts_the_statuses_of_a_run() {
        let cols = FixedColumns::measure_with(measure);
        let samples = status_samples();
        for sample in &samples {
            assert!(measure(sample) + CELL_PAD <= cols.status, "{sample}");
        }
        // And they are the texts `status_text` shows for a run.
        let statuses = [Status::Waiting, Status::Working(None), Status::Working(Some(100)), finished(Verdict::Done), finished(Verdict::DoneWithWarnings), finished(Verdict::PasswordRequired), finished(Verdict::Cancelled)];
        for status in statuses {
            let list = one("a.pdf", 1, Probe::Pending, status);
            let (text, _) = status_text(&list.entries()[0]);
            assert!(samples.contains(&text), "{text}");
        }
    }

    #[test]
    fn every_column_fits_its_header() {
        let cols = FixedColumns::measure_with(measure);
        let fits = |title: &str, width: i32| assert!(measure(title) + CELL_PAD <= width, "{title}");
        fits(t!(ListHeadName), cols.name);
        fits(t!(ListHeadPages), cols.pages);
        fits(t!(ListHeadSize), cols.size);
        fits(t!(ListHeadStatus), cols.status);
    }

    #[test]
    fn the_name_takes_what_it_needs_and_the_status_the_rest() {
        let fixed = FixedColumns { name: 90, pages: 0, size: 0, lock: 0, status: 150 };
        // Short names: the status gets the room they leave.
        assert_eq!(split(600, 200, fixed), (200 + CELL_PAD, 400 - CELL_PAD));
        // Long names: every pixel but the status's least — the empty status
        // column held 260 px while the names were cut at 275 (a user's screenshot).
        assert_eq!(split(600, 700, fixed), (450, 150));
        // A narrow window: the name keeps its least, the status is cut.
        assert_eq!(split(200, 700, fixed), (90, 110));
    }

    #[test]
    fn tallies_count_only_what_happened() {
        let mut list = FileList::default();
        let names = ["a", "b", "c", "d", "e"];
        list.add(names.iter().map(|n| Candidate { path: PathBuf::from(n), key: PathBuf::from(n), size: 1 }).collect());
        assert_eq!(tallies_text(list.entries()), "");
        let verdicts = [Verdict::Done, Verdict::Done, Verdict::Failed(Failure::NotPdf), Verdict::NotSmaller];
        for (i, verdict) in verdicts.into_iter().enumerate() {
            list.entry_mut(i).expect("entry").status = finished(verdict);
        }
        assert_eq!(tallies_text(list.entries()), "Done 2 · Not smaller 1 · Failed 1");
    }

    #[test]
    fn long_texts_get_an_ellipsis_on_character_boundaries() {
        assert_eq!(ellipsize_with("short.pdf", 200, Cut::End, measure), "short.pdf");
        assert_eq!(ellipsize_with("abcdefghij", 50, Cut::End, measure), "abcd…");
        assert_eq!(ellipsize_with("abcdef", 10, Cut::End, measure), "…");
        assert_eq!(ellipsize_with("ŻÓŁĆ.pdf", 30, Cut::End, measure), "ŻÓ…");
    }

    #[test]
    fn rows_taken_from_the_end_leave_no_empty_space() {
        on_fltk_thread(|| {
            let mut list = TableRow::new(0, 0, 300, 200, None);
            list.set_cols(1);
            list.set_rows(300);
            list.set_row_height_all(20);
            list.end();
            list.set_row_position(290);
            let bottom = list.scrollbar().value();
            // Fewer rows than before: the list stays at its new end.
            list.set_rows(250);
            list.set_row_position(240);
            let new_bottom = list.scrollbar().value();
            list.set_rows(250);
            assert!(new_bottom < bottom && list.scrollbar().value() <= new_bottom);
            // All rows fit: back at the top.
            list.set_rows(5);
            assert_eq!(list.scrollbar().value(), 0.0);
        });
    }

    #[test]
    fn a_summed_width_is_the_measured_one() {
        // Kerning pairs (AV, To, We), Polish letters, a dash and the widest glyphs.
        on_fltk_thread(|| {
            let texts = ["Bilet - WH69213052-1.pdf", "AVATAR To We.pdf", "Zażółć gęślą jaźń — ŻÓŁW.pdf", "WWWWMMMM@@@@.pdf", "iiiilll111.pdf", "Done with warnings"];
            for text in texts {
                draw::set_font(Font::Helvetica, LIST_TEXT);
                let (summed, whole) = (list_width(text), width(text));
                assert!(whole > 50 && (summed - whole).abs() <= 1, "{text}: summed {summed}, measured {whole}");
            }
        });
    }

    #[test]
    fn a_long_name_keeps_its_start_and_its_end() {
        assert_eq!(ellipsize_with("short.pdf", 200, Cut::Middle, measure), "short.pdf");
        // Two names that differ only at their end stay apart.
        assert_eq!(ellipsize_with("Bilet - WH69213052-1.pdf", 150, Cut::Middle, measure), "Bilet -…2-1.pdf");
        assert_eq!(ellipsize_with("Bilet - WH69213053.pdf", 150, Cut::Middle, measure), "Bilet -…053.pdf");
        assert_eq!(ellipsize_with("ŻÓŁĆ.pdf", 40, Cut::Middle, measure), "ŻÓ…f");
        assert_eq!(ellipsize_with("abcdef", 10, Cut::Middle, measure), "…");
    }

    #[test]
    fn keys_move_within_the_list() {
        let (last, page) = (99, 15);
        assert_eq!(row_after(Key::Down, 5, last, page), Some(6));
        assert_eq!(row_after(Key::Up, 5, last, page), Some(4));
        // Never past either end.
        assert_eq!(row_after(Key::Up, 0, last, page), Some(0));
        assert_eq!(row_after(Key::Down, last, last, page), Some(last));
        assert_eq!(row_after(Key::PageDown, 90, last, page), Some(last));
        assert_eq!(row_after(Key::PageUp, 10, last, page), Some(0));
        assert_eq!(row_after(Key::PageDown, 10, last, page), Some(25));
        assert_eq!(row_after(Key::Home, 50, last, page), Some(0));
        assert_eq!(row_after(Key::End, 50, last, page), Some(last));
        // A one-row list.
        assert_eq!(row_after(Key::Down, 0, 0, page), Some(0));
        assert_eq!(row_after(Key::Left, 5, last, page), None);
    }

    #[test]
    fn a_shift_move_selects_from_where_it_started() {
        assert_eq!(key_selection(3, 3), 3..=3);
        assert_eq!(key_selection(3, 6), 3..=6);
        // Back over the start: the other way.
        assert_eq!(key_selection(3, 1), 1..=3);
    }

    #[test]
    fn the_selection_is_read_as_it_was_made() {
        on_fltk_thread(|| {
            let mut list = TableRow::new(0, 0, 300, 200, None);
            list.set_type(TableRowSelectMode::Multi);
            list.set_cols(1);
            list.set_rows(50);
            list.end();
            select_only(&mut list, [2, 7, 49]);
            assert_eq!(selected(&list, 50), [2, 7, 49]);
            // Exactly: what was selected before goes.
            select_only(&mut list, [0]);
            assert_eq!(selected(&list, 50), [0]);
            list.select_all_rows(TableRowSelectFlag::Select);
            assert_eq!(selected(&list, 50).len(), 50);
        });
    }

    #[test]
    fn the_number_column_follows_the_list_length() {
        assert_eq!(number_digits(0), 1);
        assert_eq!(number_digits(127), 3);
        assert_eq!(number_column_w_with(3, measure), 40 + NUMBER_GAP);
    }
}
