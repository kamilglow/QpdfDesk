//! Small modal windows in the app's own look — a question, a line of text,
//! About — instead of FLTK's stock message boxes, whose bevelled icons look
//! decades old. Themed like the rest, in the middle of the
//! main window's monitor, with a ✕: Enter answers with the action, Escape and
//! ✕ cancel. Each runs its own event loop until it closes, as FLTK's did.

use super::*;

use std::cell::{Cell, RefCell};

use fltk::enums::{Cursor, Shortcut};
use fltk::input::Input;

/// Width of a question; About is wider.
const ASK_W: i32 = 440;
const ABOUT_W: i32 = 560;
/// The mark beside a question, and the icon in About.
const MARK: i32 = 40;
const PAD: i32 = 16;
/// The `!` of the warning mark: dark on its yellow in both themes (11:1).
const MARK_GLYPH: u32 = 0x1B1B_1B00;

/// The mark beside a question — every one asks about an action that
/// cannot be undone: a dark `!` on a yellow badge, as Windows warns, in both
/// themes (a white one on the dark theme's yellow was hard to read).
fn warning_mark(row: &mut Flex) {
    let mut frame = Frame::default();
    frame.draw(|f| {
        let pal = theme();
        let d = f.w().min(f.h()).min(MARK);
        let (x, y) = (f.x() + (f.w() - d) / 2, f.y());
        draw::set_draw_color(Color::from_rgbi(pal.mark));
        draw::draw_pie(x, y, d, d, 0.0, 360.0);
        draw::set_draw_color(Color::from_rgbi(MARK_GLYPH));
        draw::set_font(Font::HelveticaBold, d * 3 / 5);
        draw::draw_text2("!", x, y, d, d, Align::Center);
    });
    row.fixed(&frame, MARK);
}

/// The app's icon beside a message that only informs, and in About.
fn app_mark(row: &mut Flex) {
    let mut icon = Frame::default();
    // FLTK scales it with the window. At the top, level with the first line.
    icon.set_image(app_icon_at(32));
    icon.set_align(Align::Top | Align::Inside);
    row.fixed(&icon, MARK);
}

/// A text label: left, wrapped, `@` literal.
fn text(label: &str, bold: bool) -> Frame {
    let mut frame = Frame::default().with_label(&label_text(label));
    frame.set_align(Align::Left | Align::Inside | Align::Top | Align::Wrap | Align::Clip);
    if bold {
        frame.set_label_font(Font::HelveticaBold);
    }
    frame
}

/// A link: in the accent colour, underlined, a hand under the pointer; a
/// click opens `url` — a fixed address of ours, never one from the network
/// — in the default browser (FLTK's `fl_open_uri`: known schemes only, then
/// the shell's "open"). [`fit_link`] gives it its text.
pub(super) fn link(url: &'static str) -> Frame {
    let mut frame = Frame::default();
    frame.set_align(Align::Left | Align::Inside | Align::Clip);
    frame.set_label_color(Color::from_rgbi(theme().accent));
    frame.draw(|f| {
        // Under the label, which FLTK draws 3 px in, centred up and down.
        draw::set_font(f.label_font(), f.label_size());
        let baseline = f.y() + (f.h() + draw::height()) / 2 - draw::descent();
        draw::set_draw_color(f.label_color());
        draw::draw_line(f.x() + 3, baseline + 1, f.x() + 3 + width(&f.label()), baseline + 1);
    });
    frame.handle(move |f, event| {
        let cursor = match event {
            Event::Enter => Cursor::Hand,
            Event::Leave => Cursor::Default,
            Event::Push => return true,
            Event::Released => {
                let _ = fltk::utils::open_uri(url);
                return true;
            }
            _ => return false,
        };
        if let Some(mut win) = f.window() {
            win.set_cursor(cursor);
        }
        true
    });
    frame
}

/// `link` in `row` reading `label`, as wide as it.
pub(super) fn fit_link(row: &mut Flex, link: &mut Frame, label: &str) {
    link.set_label(&label_text(label));
    draw::set_font(link.label_font(), link.label_size());
    row.fixed(link, width(label) + LABEL_PAD);
}

/// A muted text label.
pub(super) fn muted(label: &str) -> Frame {
    let mut frame = text(label, false);
    frame.set_label_color(Color::from_rgbi(theme().muted));
    frame
}

/// A window of `w`×`h` with `title` (a file name in it shown without control
/// characters) and the app's icon.
pub(super) fn window(w: i32, h: i32, title: &str) -> Window {
    let mut win = Window::default().with_size(w, h).with_label(&printable(title));
    win.set_icon(window_icon());
    win
}

/// The buttons row: `secondary` (Cancel, Copy; when given) and `action` at
/// the right; the action answers Enter.
fn buttons(col: &mut Flex, secondary: Option<&str>, action: &str) -> (Option<Button>, Button) {
    let mut row = Flex::default().row();
    row.set_pad(8);
    let _filler = Frame::default();
    let secondary = secondary.map(|label| sized_button(&mut row, label));
    let mut ok = sized_button(&mut row, action);
    ok.set_shortcut(Shortcut::None | Key::Enter);
    row.end();
    col.fixed(&row, ROW_H);
    (secondary, ok)
}

/// Run `win` until it closes; its ✕ and Escape close it.
fn run(win: Window, owner: Option<&Window>) {
    run_with(win, owner, || {});
}

/// [`run`], calling `each_turn` after every turn of its event loop (an
/// `awake` from a thread is one).
fn run_with(mut win: Window, owner: Option<&Window>, mut each_turn: impl FnMut()) {
    win.set_callback(|win| win.hide());
    show_modal(&mut win, owner);
    while win.shown() {
        app::wait();
        each_turn();
    }
    Window::delete(win);
}

/// Ask `question` (bold) with `detail` under it, beside the warning mark —
/// every such question is about an action that cannot be undone: `true`
/// for `action`.
pub(super) fn confirm(owner: &Window, question: &str, detail: &str, action: &str) -> bool {
    ask(owner, warning_mark, question, detail, t!(ButtonCancel), action)
}

/// Ask once whether to look for a newer QpdfDesk at start — before the app
/// ever goes online. Any way out but the action is a no.
pub(super) fn ask_update_check(owner: &Window) -> bool {
    ask(owner, app_mark, t!(UpdateQuestion), t!(UpdateQuestionDetail), t!(UpdateNo), t!(UpdateYes))
}

/// The question window, `mark` beside it, as high as `detail` needs (at
/// least three lines); `true` for `action`.
fn ask(owner: &Window, mark: fn(&mut Flex), question: &str, detail: &str, way_out: &str, action: &str) -> bool {
    const QUESTION_H: i32 = 22;
    // A wrapped label is drawn 3 px in from each edge.
    draw::set_font(Font::Helvetica, app::font_size());
    let (_, detail_h) = draw::wrap_measure(detail, ASK_W - 2 * PAD - MARK - 14 - 6, true);
    let h = 2 * PAD + QUESTION_H + 4 + (detail_h + 6).max(50) + 12 + ROW_H;
    let answer = Rc::new(Cell::new(false));
    let win = window(ASK_W, h, "QpdfDesk");
    let mut col = Flex::default_fill().column();
    col.set_margin(PAD);
    col.set_pad(12);
    let mut row = Flex::default().row();
    row.set_pad(14);
    mark(&mut row);
    let mut lines = Flex::default().column();
    lines.set_pad(4);
    let question = text(question, true);
    lines.fixed(&question, QUESTION_H);
    let _detail = text(detail, false);
    lines.end();
    row.end();
    let (cancel, mut ok) = buttons(&mut col, Some(way_out), action);
    col.end();
    win.end();
    if let Some(cancel) = &cancel {
        closes(cancel, &win);
    }
    {
        let (win, answer) = (win.clone(), Rc::clone(&answer));
        ok.clone().set_callback(move |_| {
            answer.set(true);
            win.clone().hide();
        });
    }
    let _ = ok.take_focus();
    run(win, Some(owner));
    answer.get()
}

/// Ask for a line of text under `prompt`: `None` when cancelled.
pub(super) fn ask_text(owner: &Window, title: &str, prompt: &str, action: &str) -> Option<String> {
    let answer: Rc<RefCell<Option<String>>> = Rc::default();
    let win = window(ASK_W, 150, title);
    let mut col = Flex::default_fill().column();
    col.set_margin(PAD);
    col.set_pad(10);
    let prompt = text(prompt, false);
    col.fixed(&prompt, 22);
    let mut input = Input::default();
    col.fixed(&input, ROW_H - 4);
    let _filler = Frame::default();
    let (cancel, ok) = buttons(&mut col, Some(t!(ButtonCancel)), action);
    col.end();
    win.end();
    if let Some(cancel) = &cancel {
        closes(cancel, &win);
    }
    {
        let (win, answer, input) = (win.clone(), Rc::clone(&answer), input.clone());
        ok.clone().set_callback(move |_| {
            *answer.borrow_mut() = Some(input.value());
            win.clone().hide();
        });
    }
    let _ = input.take_focus();
    run(win, Some(owner));
    answer.take()
}

/// A message with OK, before the main window exists ("already running").
pub(super) fn message(text_line: &str) {
    let win = window(ASK_W, 110, "QpdfDesk");
    let mut col = Flex::default_fill().column();
    col.set_margin(PAD);
    col.set_pad(12);
    let mut row = Flex::default().row();
    row.set_pad(14);
    app_mark(&mut row);
    let _line = text(text_line, true);
    row.end();
    let (_, ok) = buttons(&mut col, None, t!(ButtonOk));
    col.end();
    win.end();
    closes(&ok, &win);
    run(win, None);
}

/// A click on `button` closes `win`.
fn closes(button: &Button, win: &Window) {
    let win = win.clone();
    button.clone().set_callback(move |_| win.clone().hide());
}

/// The About window: what the app is, its version, release date, author,
/// licence, the QPDF in use — which "Copy" puts on the clipboard with the
/// version for a report — and the update check: at start or now.
pub(super) fn about(state: &SharedState, widgets: &Widgets) {
    let version = env!("CARGO_PKG_VERSION");
    let released = env!("QD_RELEASE_DATE");
    let author = env!("QD_AUTHOR");
    let qpdf = state.borrow().qpdf.clone();
    // A path has no spaces to wrap at: the version, then the path on its own line.
    let qpdf_line = qpdf.map_or_else(|| t!(AboutQpdfNotFound).to_string(), |q| format!("{}\n{}", q.version, q.exe.display()));
    let win = window(ABOUT_W, 360 + ROW_H + 8, t!(AboutTitle));
    let mut col = Flex::default_fill().column();
    col.set_margin(PAD + 4);
    col.set_pad(8);
    let mut head = Flex::default().row();
    head.set_pad(14);
    app_mark(&mut head);
    let mut names = Flex::default().column();
    names.set_pad(0);
    let mut name = text("QpdfDesk", true);
    name.set_label_size(app::font_size() + 6);
    names.fixed(&name, 26);
    let _version = muted(&match released {
        "" => t!(AboutVersionUnreleased, version = version),
        date => t!(AboutVersion, version = version, date = date),
    });
    names.end();
    head.end();
    col.fixed(&head, MARK + 4);
    let description = text(t!(AboutDescription), false);
    col.fixed(&description, 40);
    let license = concat!("MIT — ", env!("QD_COPYRIGHT"));
    // (label, value, lines it may take); `None` = the link to the project.
    let facts = [
        (t!(AboutAuthor), Some(author), 1),
        (t!(AboutWebsite), None, 1),
        (t!(AboutLicense), Some(license), 1),
        (t!(AboutQpdf), Some(qpdf_line.as_str()), 2),
    ];
    // The names in bold, as wide as the widest in the language shown.
    draw::set_font(Font::HelveticaBold, app::font_size());
    let keys = facts.iter().map(|(key, _, _)| *key).chain([t!(AboutUpdates)]);
    let key_w = keys.map(|key| width(key) + LABEL_PAD).max().unwrap_or(0).max(100);
    let key_cell = |row: &mut Flex, key: &str| {
        row.set_pad(8);
        let key = text(key, true);
        row.fixed(&key, key_w);
        key
    };
    for (key, value, lines) in facts {
        let mut row = Flex::default().row();
        key_cell(&mut row, key);
        match value {
            Some(value) => {
                text(value, false);
            }
            None => fit_link(&mut row, &mut link(update::REPOSITORY), update::REPOSITORY.trim_start_matches("https://")),
        }
        row.end();
        col.fixed(&row, 20 * lines + 2);
    }
    // Updates: whether to look at start, and a look now.
    let mut updates = Flex::default().row();
    // Level with the controls beside it.
    key_cell(&mut updates, t!(AboutUpdates)).set_align(Align::Left | Align::Inside);
    let mut at_start = check(&mut updates, t!(AboutCheckAtStart), state.borrow().settings.check_updates == Some(true));
    let mut check_now = sized_button(&mut updates, t!(AboutCheckNow));
    let mut answer = Frame::default();
    answer.set_align(Align::Left | Align::Inside | Align::Clip);
    let mut release = link(update::LATEST_PAGE);
    release.hide();
    updates.end();
    col.fixed(&updates, ROW_H);
    let note = muted(t!(AboutQpdfNote));
    col.fixed(&note, 40);
    let _filler = Frame::default();
    let (copy, close) = buttons(&mut col, Some(t!(ButtonCopy)), t!(ButtonClose));
    col.end();
    win.end();
    if let Some(mut copy) = copy {
        let details = format!("QpdfDesk {version} ({released})\nQPDF {}", qpdf_line.replace('\n', ", "));
        copy.set_tooltip(t!(AboutCopyTip));
        copy.set_callback(move |_| app::copy(&details));
    }
    {
        // Off hides the news at once.
        let (state, mut widgets) = (state.clone(), widgets.clone());
        at_start.set_callback(move |button| {
            let mut st = state.borrow_mut();
            st.settings.check_updates = Some(button.value());
            save_settings(&st, &widgets.win);
            if !button.value() {
                show_update(&mut widgets, None);
            }
        });
    }
    // The answer comes into this window's loop, not the main window's.
    let (tx, rx) = mpsc::channel();
    {
        let (mut answer, mut release) = (answer.clone(), release.clone());
        check_now.set_callback(move |button| {
            button.deactivate();
            release.hide();
            answer.show();
            set_label(&mut answer, t!(UpdateChecking), None);
            tasks::spawn_update_check(tx.clone(), Arc::new(app::awake));
        });
    }
    closes(&close, &win);
    // Dev builds: QD_TOOL=check-now presses "Check now".
    #[cfg(debug_assertions)]
    if std::env::var("QD_TOOL").as_deref() == Ok("check-now") {
        check_now.do_callback();
    }
    let (state, mut widgets) = (state.clone(), widgets.clone());
    run_with(win, Some(&widgets.win.clone()), move || {
        let Ok(Work::UpdateChecked(latest)) = rx.try_recv() else { return };
        check_now.activate();
        let text = match latest {
            Some(latest) => match release_found(&mut state.borrow_mut(), &mut widgets, latest) {
                Some(newer) => {
                    answer.hide();
                    fit_link(&mut updates, &mut release, &t!(UpdateAvailable, version = newer));
                    release.show();
                    updates.layout();
                    return;
                }
                None => t!(UpdateNewest),
            },
            None => t!(UpdateFailed),
        };
        set_label(&mut answer, text, None);
    });
}
