//! Files dragged onto the window. Only the list and the fields that hold a
//! path take them, each only what fits it: while a drag is over one, the
//! cursor says "copy" and the target is outlined; anywhere else it says no.
//!
//! The main window has a drop target of its own ([`qpdf_desk::dropped`]),
//! which takes files from any program — also the ones a program only holds,
//! such as an e-mail's attachments: they are saved to Downloads first.
//! FLTK's own target, which the other windows keep, gets no for every drag
//! ([`is_drag`]): a text field would take the paths as typed text.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use fltk::{app, draw, enums::{Color, Event}, prelude::*, widget::Widget, window::Window};
use qpdf_desk::core::scandir::is_pdf_file;
use qpdf_desk::dropped::{self, Drag, Dropped};
use qpdf_desk::platform::{self, Point};
use qpdf_desk::text::{self, Msg};
use qpdf_desk::t;

/// Where a drop can land.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Target {
    /// The list: files and folders to add.
    List,
    /// Stamp / background: its one PDF file.
    Overlay,
    /// Attachments: files to embed.
    Attachments,
    /// Output: the one folder of the results.
    OutputFolder,
}

/// The targets of the main window, and the one under a drag.
struct Zones {
    win: Window,
    targets: Vec<(Target, Widget)>,
    /// Asked once per target a drag enters; `false` refuses it (it may say
    /// why in the status line).
    accepts: RefCell<Box<dyn FnMut(Target) -> bool>>,
    /// The target under the drag and whether it takes it (outlined if so).
    hover: Cell<Option<(Target, bool)>>,
}

/// Width of the outline around the target under a drag.
const OUTLINE: i32 = 2;

/// `targets` of `win` take drops, as long as `accepts` says so; `dropped`
/// gets each drop's target and the paths of what fits it — or why nothing
/// does.
pub(super) fn install(
    win: &mut Window,
    targets: Vec<(Target, Widget)>,
    accepts: impl FnMut(Target) -> bool + 'static,
    mut dropped: impl FnMut(Target, Result<Vec<PathBuf>, String>) + 'static,
) {
    let zones = Rc::new(Zones { win: win.clone(), targets, accepts: RefCell::new(Box::new(accepts)), hover: Cell::new(None) });
    {
        let zones = zones.clone();
        win.draw(move |_| {
            let Some((target, true)) = zones.hover.get() else { return };
            if let Some((_, widget)) = zones.targets.iter().find(|(t, _)| *t == target) {
                draw::set_draw_color(Color::from_rgbi(super::theme().accent));
                for inset in 0..OUTLINE {
                    draw::draw_rect(widget.x() + inset, widget.y() + inset, widget.w() - 2 * inset, widget.h() - 2 * inset);
                }
            }
        });
    }
    let handler = move |drag: Drag| match drag {
        Drag::Over(point) => zones.hover(point),
        Drag::Leave => {
            zones.set_hover(None);
            false
        }
        Drag::Drop(files) => {
            // Where the last move over the window left it.
            let target = zones.hover.get().filter(|(_, takes)| *takes).map(|(target, _)| target);
            zones.set_hover(None);
            let Some(target) = target else { return false };
            dropped(target, take(target, files));
            true
        }
    };
    // SAFETY: the main window, shown, on the UI thread, where FLTK has
    // initialised OLE for its own drop targets.
    unsafe { dropped::register(win.raw_handle(), handler) };
}

/// Whether `event` is one of the drags FLTK hands a window — all refused:
/// the main window's come through its own target.
pub(super) fn is_drag(event: Event) -> bool {
    matches!(event, Event::DndEnter | Event::DndDrag | Event::DndLeave | Event::DndRelease)
}

impl Zones {
    /// A drag moved to `point` (screen pixels): outline the target under
    /// it; `true` when it takes the drop.
    fn hover(&self, point: Point) -> bool {
        // A dialog open: the main window takes nothing.
        let now = if app::modal().is_some() { None } else { self.under(point) };
        self.set_hover(now);
        now.is_some_and(|(_, takes)| takes)
    }

    /// The target at `point` and whether it takes the drag — asked only when
    /// the drag enters it.
    fn under(&self, point: Point) -> Option<(Target, bool)> {
        // FLTK's own units, as its drop target counts them.
        let scale = app::screen_scale(self.win.screen_num());
        let x = (point.x as f32 / scale) as i32 - self.win.x();
        let y = (point.y as f32 / scale) as i32 - self.win.y();
        let (target, _) = self.targets.iter().find(|(_, w)| w.visible_r() && (w.x()..w.x() + w.w()).contains(&x) && (w.y()..w.y() + w.h()).contains(&y))?;
        match self.hover.get() {
            Some((same, takes)) if same == *target => Some((same, takes)),
            _ => Some((*target, (self.accepts.borrow_mut())(*target))),
        }
    }

    /// Mark `now` as under the drag, repainting the outline when it moved.
    fn set_hover(&self, now: Option<(Target, bool)>) {
        if self.hover.replace(now) != now {
            self.win.clone().redraw();
            // The drag holds the pointer: nothing else would paint it now.
            app::flush();
        }
    }
}

/// The paths of what a drop on `target` gives, or why it gives none. Files
/// a program holds are saved to Downloads first — for the list, only PDFs.
fn take(target: Target, files: &Dropped) -> Result<Vec<PathBuf>, String> {
    fit(target, files.count(), || files.folders()).map_err(|why| text::get(why).to_string())?;
    let downloads = files.held().then(platform::downloads_dir).flatten();
    let wanted = |name: &str| target != Target::List || is_pdf_file(Path::new(name));
    files.paths(wanted, downloads.as_deref()).map_err(|failure| {
        let folder = downloads.as_deref().map(|dir| dir.display().to_string()).unwrap_or_default();
        t!(DropNotSaved, folder = folder, why = failure.sentence())
    })
}

/// Whether a drop of `count` files, `folders` of them folders, fits
/// `target`: the overlay takes one file, the output one folder, the
/// attachments only files. The list takes everything, unlooked at:
/// thousands of paths dropped at once are sorted out by the worker that
/// adds them, not on the UI thread.
fn fit(target: Target, count: usize, folders: impl Fn() -> usize) -> Result<(), Msg> {
    match target {
        Target::List => Ok(()),
        Target::Overlay if count != 1 || folders() > 0 => Err(Msg::DropOnePdf),
        Target::OutputFolder if count != 1 || folders() != 1 => Err(Msg::DropOneFolder),
        Target::Attachments if folders() > 0 => Err(Msg::DropFilesOnly),
        Target::Overlay | Target::OutputFolder | Target::Attachments => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_target_takes_only_what_fits_it() {
        let no_folders = || 0;
        let one_folder = || 1;
        assert_eq!(fit(Target::List, 2, || panic!("never looked at")), Ok(()));
        assert_eq!(fit(Target::Overlay, 1, no_folders), Ok(()));
        assert_eq!(fit(Target::Overlay, 2, no_folders), Err(Msg::DropOnePdf), "not the first of several");
        assert_eq!(fit(Target::Overlay, 1, one_folder), Err(Msg::DropOnePdf));
        assert_eq!(fit(Target::OutputFolder, 1, one_folder), Ok(()));
        assert_eq!(fit(Target::OutputFolder, 1, no_folders), Err(Msg::DropOneFolder));
        assert_eq!(fit(Target::OutputFolder, 2, || 2), Err(Msg::DropOneFolder));
        assert_eq!(fit(Target::Attachments, 2, no_folders), Ok(()));
        assert_eq!(fit(Target::Attachments, 2, one_folder), Err(Msg::DropFilesOnly));
    }

    #[test]
    fn fltk_gets_no_for_every_drag() {
        for event in [Event::DndEnter, Event::DndDrag, Event::DndLeave, Event::DndRelease] {
            assert!(is_drag(event), "{event:?}");
        }
        assert!(!is_drag(Event::Paste), "a paste is the focused field's");
    }
}
