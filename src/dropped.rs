//! Files dragged onto a window from any program: the window's own OLE drop
//! target, in place of FLTK's. FLTK's reads text before file names, so from
//! a program offering both — some file managers do — it handed over the text
//! instead of the files; and it refuses files that exist only inside the
//! program they come from, such as an e-mail's attachment
//! (`fl_dnd_win32.cxx`, FLTK 1.4). This one takes the paths of the files
//! (`CF_HDROP`), else the files the program holds (`FileGroupDescriptorW` +
//! `FileContents`), which are saved into a folder first: each under a safe
//! name, never over an existing file, marked as coming from the Internet.
//!
//! Windows calls the target on the thread that registered it, the UI
//! thread; what was dropped is readable only while the drop is handled.

use std::cell::{Cell, RefCell};
use std::ffi::{c_void, OsString};
use std::io::{self, Write};
use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};

use crate::core::outcome::{self, Failure};
use crate::core::output;
use crate::core::sanitize;
use crate::platform::{self, Guid, Point};
use crate::t;

/// A drag over the window, as the handler hears of it.
pub enum Drag<'a> {
    /// Over the window, at a point in screen pixels: whether it may drop here.
    Over(Point),
    /// Gone, nothing dropped.
    Leave,
    /// Dropped where the last `Over` was: whether it was taken.
    Drop(&'a Dropped<'a>),
}

/// The files of a drop.
pub struct Dropped<'a> {
    data: &'a DataObject,
    /// The clipboard format of a held file's contents.
    contents: u16,
    files: Files,
}

enum Files {
    /// Files on disk.
    Paths(Vec<PathBuf>),
    /// Files only the program they come from holds, in its order.
    Held(Vec<Held>),
}

/// A file a program holds, as its descriptor tells.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Held {
    /// Its name, maybe with folders before it (`a\b.pdf`).
    name: String,
    folder: bool,
    /// Its size, when told.
    size: Option<u64>,
}

impl Dropped<'_> {
    /// How many files and folders were dropped.
    pub fn count(&self) -> usize {
        match &self.files {
            Files::Paths(paths) => paths.len(),
            Files::Held(held) => held.len(),
        }
    }

    /// How many of them are folders.
    pub fn folders(&self) -> usize {
        match &self.files {
            Files::Paths(paths) => paths.iter().filter(|path| path.is_dir()).count(),
            Files::Held(held) => held.iter().filter(|held| held.folder).count(),
        }
    }

    /// Whether the files must be saved before they can be used.
    pub fn held(&self) -> bool {
        matches!(self.files, Files::Held(_))
    }

    /// The paths of the dropped files. Files a program holds are saved into
    /// `dir` first, those `wanted` by their name; a folder it holds is not.
    pub fn paths(&self, wanted: impl Fn(&str) -> bool, dir: Option<&Path>) -> Result<Vec<PathBuf>, Failure> {
        let held = match &self.files {
            Files::Paths(paths) => return Ok(paths.clone()),
            Files::Held(held) => held,
        };
        let dir = dir.ok_or_else(|| Failure::Other(t!(FailureNoFolder).into()))?;
        held.iter().enumerate().filter(|(_, held)| !held.folder && wanted(&held.name)).map(|(index, held)| self.save(index, held, dir)).collect()
    }

    /// Save the `index`-th held file into `dir`: its final path.
    fn save(&self, index: usize, held: &Held, dir: &Path) -> Result<PathBuf, Failure> {
        let format = FormatEtc::new(self.contents, i32::try_from(index).unwrap_or(-1), TYMED_ISTREAM | TYMED_HGLOBAL);
        let contents = self.data.get(&format).ok_or_else(|| Failure::Other(t!(FailureNotHandedOver).into()))?;
        let target = dir.join(sanitize::file_name(&held.name));
        output::save_from_outside(&target, |file, room| contents.copy(file, held.size, room)).map(|(path, _)| path)
    }
}

/// Register a drop target for `hwnd`, in place of the one FLTK gave it;
/// `handler` hears of every drag that carries files. Should Windows refuse
/// it, the window takes no drop. The target lives as long as the program.
///
/// # Safety
/// `hwnd` is a window of this thread, which has OLE initialised (FLTK does).
pub unsafe fn register(hwnd: *mut c_void, handler: impl FnMut(Drag) -> bool + 'static) {
    let target: &'static Target = Box::leak(Box::new(Target::new(Box::new(handler))));
    RevokeDragDrop(hwnd);
    RegisterDragDrop(hwnd, std::ptr::from_ref(target).cast_mut().cast());
}

/// What hears of the drags.
type Handler = Box<dyn FnMut(Drag) -> bool>;

/// The parts of `IDropTarget` it answers with.
#[repr(C)]
struct Target {
    vtbl: &'static TargetVtbl,
    refs: Cell<u32>,
    /// Whether the drag over the window carries files.
    files: Cell<bool>,
    formats: Formats,
    handler: RefCell<Handler>,
}

#[repr(C)]
struct TargetVtbl {
    query_interface: unsafe extern "system" fn(*mut Target, *const Guid, *mut *mut c_void) -> HResult,
    add_ref: unsafe extern "system" fn(*mut Target) -> u32,
    release: unsafe extern "system" fn(*mut Target) -> u32,
    drag_enter: unsafe extern "system" fn(*mut Target, *mut DataObject, u32, Point, *mut u32) -> HResult,
    drag_over: unsafe extern "system" fn(*mut Target, u32, Point, *mut u32) -> HResult,
    drag_leave: unsafe extern "system" fn(*mut Target) -> HResult,
    drop: unsafe extern "system" fn(*mut Target, *mut DataObject, u32, Point, *mut u32) -> HResult,
}

static TARGET_VTBL: TargetVtbl = TargetVtbl { query_interface, add_ref, release, drag_enter, drag_over, drag_leave, drop: drag_drop };

impl Target {
    fn new(handler: Handler) -> Target {
        Target { vtbl: &TARGET_VTBL, refs: Cell::new(1), files: Cell::new(false), formats: Formats::new(), handler: RefCell::new(handler) }
    }

    /// Whether the handler takes `drag` — asked only of one carrying files.
    fn takes(&self, drag: Drag) -> bool {
        self.files.get() && (self.handler.borrow_mut())(drag)
    }
}

/// The effect of a drag, in place of the ones its source allows: a copy
/// when taken, never a move — the program it comes from must not delete
/// what was dropped.
unsafe fn set_effect(effect: *mut u32, takes: bool) {
    if let Some(effect) = effect.as_mut() {
        *effect = if takes { *effect & DROPEFFECT_COPY } else { DROPEFFECT_NONE };
    }
}

unsafe extern "system" fn query_interface(this: *mut Target, iid: *const Guid, out: *mut *mut c_void) -> HResult {
    if out.is_null() {
        return E_POINTER;
    }
    let known = !iid.is_null() && (*iid == IID_IUNKNOWN || *iid == IID_IDROPTARGET);
    *out = if known { this.cast() } else { std::ptr::null_mut() };
    if !known {
        return E_NOINTERFACE;
    }
    add_ref(this);
    S_OK
}

unsafe extern "system" fn add_ref(this: *mut Target) -> u32 {
    let refs = &(*this).refs;
    refs.set(refs.get().saturating_add(1));
    refs.get()
}

/// Never frees: the target lives as long as the program.
unsafe extern "system" fn release(this: *mut Target) -> u32 {
    let refs = &(*this).refs;
    refs.set(refs.get().saturating_sub(1).max(1));
    refs.get()
}

unsafe extern "system" fn drag_enter(this: *mut Target, data: *mut DataObject, _keys: u32, point: Point, effect: *mut u32) -> HResult {
    let target = &*this;
    target.files.set(data.as_ref().is_some_and(|data| target.formats.files_in(data)));
    set_effect(effect, target.takes(Drag::Over(point)));
    S_OK
}

unsafe extern "system" fn drag_over(this: *mut Target, _keys: u32, point: Point, effect: *mut u32) -> HResult {
    set_effect(effect, (*this).takes(Drag::Over(point)));
    S_OK
}

unsafe extern "system" fn drag_leave(this: *mut Target) -> HResult {
    let target = &*this;
    target.takes(Drag::Leave);
    target.files.set(false);
    S_OK
}

unsafe extern "system" fn drag_drop(this: *mut Target, data: *mut DataObject, _keys: u32, _point: Point, effect: *mut u32) -> HResult {
    let target = &*this;
    let dropped = data.as_ref().filter(|_| target.files.get()).and_then(|data| target.formats.read(data));
    let takes = match &dropped {
        Some(dropped) => target.takes(Drag::Drop(dropped)),
        None => {
            target.takes(Drag::Leave);
            false
        }
    };
    target.files.set(false);
    set_effect(effect, takes);
    S_OK
}

/// The clipboard formats of the files a program holds.
struct Formats {
    descriptor: u16,
    contents: u16,
}

impl Formats {
    fn new() -> Formats {
        let register = |name: &str| u16::try_from(unsafe { RegisterClipboardFormatW(platform::wide(name).as_ptr()) }).unwrap_or(0);
        Formats { descriptor: register("FileGroupDescriptorW"), contents: register("FileContents") }
    }

    /// Whether `data` carries files of either kind.
    fn files_in(&self, data: &DataObject) -> bool {
        [CF_HDROP, self.descriptor].into_iter().any(|format| format != 0 && data.offers(&FormatEtc::new(format, -1, TYMED_HGLOBAL)))
    }

    /// The files of `data`: their paths, else the ones a program holds.
    fn read<'a>(&self, data: &'a DataObject) -> Option<Dropped<'a>> {
        let files = match data.get(&FormatEtc::new(CF_HDROP, -1, TYMED_HGLOBAL)) {
            Some(drop) => Files::Paths(drop.paths()),
            None => Files::Held(data.get(&FormatEtc::new(self.descriptor, -1, TYMED_HGLOBAL))?.locked(held_files)),
        };
        Some(Dropped { data, contents: self.contents, files })
    }
}

/// Size of one `FILEDESCRIPTORW`, and where its parts are.
const DESCRIPTOR: usize = 592;
const FLAGS_AT: usize = 0;
const ATTRIBUTES_AT: usize = 36;
const SIZE_AT: usize = 64;
const NAME_AT: usize = 72;
/// `FD_ATTRIBUTES`, `FD_FILESIZE`: which parts are told.
const FD_ATTRIBUTES: u32 = 0x4;
const FD_FILESIZE: u32 = 0x40;
const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;

/// The files of a `FILEGROUPDESCRIPTORW`: a count, then a descriptor each.
fn held_files(bytes: &[u8]) -> Vec<Held> {
    let count = bytes.get(..4).map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let (descriptors, _) = bytes.get(4..).unwrap_or_default().as_chunks::<DESCRIPTOR>();
    descriptors
        .iter()
        .take(usize::try_from(count).unwrap_or(0))
        .map(|d| {
            let u32_at = |at: usize| u32::from_le_bytes([d[at], d[at + 1], d[at + 2], d[at + 3]]);
            let flags = u32_at(FLAGS_AT);
            let (units, _) = d[NAME_AT..].as_chunks::<2>();
            let name: Vec<u16> = units.iter().map(|&unit| u16::from_le_bytes(unit)).take_while(|&c| c != 0).collect();
            Held {
                name: String::from_utf16_lossy(&name),
                folder: flags & FD_ATTRIBUTES != 0 && u32_at(ATTRIBUTES_AT) & FILE_ATTRIBUTE_DIRECTORY != 0,
                size: (flags & FD_FILESIZE != 0).then(|| u64::from(u32_at(SIZE_AT)) << 32 | u64::from(u32_at(SIZE_AT + 4))),
            }
        })
        .collect()
}

// ---- COM and Win32 ----

type HResult = i32;
const S_OK: HResult = 0;
const E_NOINTERFACE: HResult = 0x8000_4002_u32 as i32;
const E_POINTER: HResult = 0x8000_4003_u32 as i32;

const DROPEFFECT_NONE: u32 = 0;
const DROPEFFECT_COPY: u32 = 1;
const CF_HDROP: u16 = 15;
const DVASPECT_CONTENT: u32 = 1;
const TYMED_HGLOBAL: u32 = 1;
const TYMED_ISTREAM: u32 = 4;

const IID_IUNKNOWN: Guid = Guid(0, 0, 0, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
const IID_IDROPTARGET: Guid = Guid(0x122, 0, 0, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);

/// `FORMATETC`.
#[repr(C)]
struct FormatEtc {
    format: u16,
    device: *mut c_void,
    aspect: u32,
    index: i32,
    tymed: u32,
}

impl FormatEtc {
    fn new(format: u16, index: i32, tymed: u32) -> FormatEtc {
        FormatEtc { format, device: std::ptr::null_mut(), aspect: DVASPECT_CONTENT, index, tymed }
    }
}

/// `STGMEDIUM`, released when dropped.
#[repr(C)]
struct Medium {
    tymed: u32,
    /// The `HGLOBAL` or the `IStream*`, as `tymed` says.
    handle: *mut c_void,
    release_with: *mut c_void,
}

impl Medium {
    /// The paths of a `CF_HDROP`.
    fn paths(&self) -> Vec<PathBuf> {
        // SAFETY: a `CF_HDROP` medium holds an `HDROP` in its `HGLOBAL`;
        // with no buffer the call tells a count or a length.
        let query = |index: u32, buffer: *mut u16, chars: usize| unsafe { DragQueryFileW(self.handle, index, buffer, chars as u32) as usize };
        let count = query(u32::MAX, std::ptr::null_mut(), 0) as u32;
        (0..count)
            .map(|index| {
                let mut buffer = vec![0u16; query(index, std::ptr::null_mut(), 0) + 1];
                let length = query(index, buffer.as_mut_ptr(), buffer.len()).min(buffer.len());
                PathBuf::from(OsString::from_wide(&buffer[..length]))
            })
            .collect()
    }

    /// What `read` makes of the bytes of an `HGLOBAL` medium, read in place.
    fn locked<R>(&self, read: impl FnOnce(&[u8]) -> R) -> R {
        // SAFETY: the memory stays locked while it is read.
        unsafe {
            let at = GlobalLock(self.handle).cast::<u8>();
            if at.is_null() {
                return read(&[]);
            }
            let result = read(std::slice::from_raw_parts(at, GlobalSize(self.handle)));
            GlobalUnlock(self.handle);
            result
        }
    }

    /// Write its contents — `size` bytes when told — into `file`, failing
    /// past `room` bytes.
    fn copy(&self, file: &mut impl Write, size: Option<u64>, room: u64) -> Result<(), Failure> {
        let written = |e: io::Error| outcome::from_io_error(&e);
        if size.is_some_and(|size| size > room) {
            return Err(Failure::NoDiskSpace);
        }
        if self.tymed == TYMED_HGLOBAL {
            // A memory block may be longer than the file it holds.
            return self.locked(|bytes| {
                let length = size.map_or(bytes.len(), |size| usize::try_from(size).unwrap_or(usize::MAX).min(bytes.len()));
                file.write_all(&bytes[..length]).map_err(written)
            });
        }
        let stream = self.handle.cast::<Stream>();
        // SAFETY: an `ISTREAM` medium holds a live `IStream*`; its first
        // read starts where the program left it, so it goes back first.
        unsafe { ((*(*stream).vtbl).seek)(stream, 0, 0, std::ptr::null_mut()) };
        let mut buffer = vec![0u8; 64 << 10];
        let mut total = 0u64;
        loop {
            let mut read = 0u32;
            let result = unsafe { ((*(*stream).vtbl).read)(stream, buffer.as_mut_ptr().cast(), buffer.len() as u32, &mut read) };
            if result < 0 {
                return Err(Failure::Other(t!(FailureNotHandedOver).into()));
            }
            if read == 0 {
                return Ok(());
            }
            total = total.saturating_add(u64::from(read));
            if total > room {
                return Err(Failure::NoDiskSpace);
            }
            file.write_all(&buffer[..read as usize]).map_err(written)?;
        }
    }
}

impl Drop for Medium {
    fn drop(&mut self) {
        // SAFETY: filled in by `GetData`, released once.
        unsafe { ReleaseStgMedium(self) };
    }
}

/// An `IDataObject`, as far as it is used.
#[repr(C)]
struct DataObject {
    vtbl: *const DataObjectVtbl,
}

#[repr(C)]
struct DataObjectVtbl {
    query_interface: *const c_void,
    add_ref: *const c_void,
    release: *const c_void,
    get_data: unsafe extern "system" fn(*const DataObject, *const FormatEtc, *mut Medium) -> HResult,
    get_data_here: *const c_void,
    query_get_data: unsafe extern "system" fn(*const DataObject, *const FormatEtc) -> HResult,
}

impl DataObject {
    fn offers(&self, format: &FormatEtc) -> bool {
        // SAFETY: Windows hands a live `IDataObject` to the target.
        unsafe { ((*self.vtbl).query_get_data)(self, format) == S_OK }
    }

    fn get(&self, format: &FormatEtc) -> Option<Medium> {
        // Empty (`TYMED_NULL`) unless filled in: releasing it does nothing.
        let mut medium = Medium { tymed: 0, handle: std::ptr::null_mut(), release_with: std::ptr::null_mut() };
        // SAFETY: as above; once filled in, the medium is ours to release.
        let got = unsafe { ((*self.vtbl).get_data)(self, format, &mut medium) } == S_OK;
        (got && !medium.handle.is_null() && medium.tymed & format.tymed != 0).then_some(medium)
    }
}

/// An `IStream`, as far as it is used.
#[repr(C)]
struct Stream {
    vtbl: *const StreamVtbl,
}

#[repr(C)]
struct StreamVtbl {
    query_interface: *const c_void,
    add_ref: *const c_void,
    release: *const c_void,
    read: unsafe extern "system" fn(*mut Stream, *mut c_void, u32, *mut u32) -> HResult,
    write: *const c_void,
    seek: unsafe extern "system" fn(*mut Stream, i64, u32, *mut u64) -> HResult,
}

#[link(name = "ole32")]
extern "system" {
    fn RegisterDragDrop(hwnd: *mut c_void, target: *mut c_void) -> HResult;
    fn RevokeDragDrop(hwnd: *mut c_void) -> HResult;
    fn ReleaseStgMedium(medium: *mut Medium);
}

#[link(name = "shell32")]
extern "system" {
    fn DragQueryFileW(drop: *mut c_void, index: u32, file: *mut u16, chars: u32) -> u32;
}

#[link(name = "user32")]
extern "system" {
    fn RegisterClipboardFormatW(name: *const u16) -> u32;
}

#[link(name = "kernel32")]
extern "system" {
    fn GlobalLock(memory: *mut c_void) -> *mut c_void;
    fn GlobalUnlock(memory: *mut c_void) -> i32;
    fn GlobalSize(memory: *mut c_void) -> usize;
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::ManuallyDrop;
    use std::rc::Rc;

    #[link(name = "ole32")]
    extern "system" {
        fn OleInitialize(reserved: *mut c_void) -> HResult;
    }

    #[link(name = "shell32")]
    extern "system" {
        fn SHCreateDataObject(
            folder: *const c_void,
            count: u32,
            items: *const c_void,
            inner: *mut c_void,
            iid: *const Guid,
            out: *mut *mut c_void,
        ) -> HResult;
    }

    #[link(name = "shlwapi")]
    extern "system" {
        fn SHCreateMemStream(data: *const u8, size: u32) -> *mut c_void;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GlobalAlloc(flags: u32, bytes: usize) -> *mut c_void;
    }

    const IID_IDATAOBJECT: Guid = Guid(0x10E, 0, 0, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
    const CF_UNICODETEXT: u16 = 13;
    const DROPEFFECT_MOVE: u32 = 2;

    /// The parts of `IDataObject` a test fills it with, and lets it go by.
    #[repr(C)]
    struct FillVtbl {
        query_interface: *const c_void,
        add_ref: *const c_void,
        release: unsafe extern "system" fn(*mut DataObject) -> u32,
        skipped: [*const c_void; 4],
        set_data: unsafe extern "system" fn(*mut DataObject, *const FormatEtc, *mut Medium, i32) -> HResult,
    }

    /// The shell's own data object holding `items`: format, index, medium.
    struct Data(*mut DataObject);

    impl Data {
        fn new(items: Vec<(u16, i32, Medium)>) -> Data {
            let mut data = std::ptr::null_mut();
            unsafe {
                // Once per thread; again it only says so.
                OleInitialize(std::ptr::null_mut());
                let made = SHCreateDataObject(std::ptr::null(), 0, std::ptr::null(), std::ptr::null_mut(), &IID_IDATAOBJECT, &mut data);
                assert_eq!(made, S_OK);
                let data = data.cast::<DataObject>();
                for (format, index, medium) in items {
                    // Handed over: the data object releases it.
                    let mut medium = ManuallyDrop::new(medium);
                    let set = ((*(*data).vtbl.cast::<FillVtbl>()).set_data)(data, &FormatEtc::new(format, index, medium.tymed), &mut *medium, 1);
                    assert_eq!(set, S_OK);
                }
                Data(data)
            }
        }
    }

    impl Drop for Data {
        fn drop(&mut self) {
            unsafe { ((*(*self.0).vtbl.cast::<FillVtbl>()).release)(self.0) };
        }
    }

    fn global(bytes: &[u8]) -> Medium {
        unsafe {
            let memory = GlobalAlloc(0x2, bytes.len());
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), GlobalLock(memory).cast(), bytes.len());
            GlobalUnlock(memory);
            Medium { tymed: TYMED_HGLOBAL, handle: memory, release_with: std::ptr::null_mut() }
        }
    }

    fn stream(bytes: &[u8]) -> Medium {
        let handle = unsafe { SHCreateMemStream(bytes.as_ptr(), bytes.len() as u32) };
        Medium { tymed: TYMED_ISTREAM, handle, release_with: std::ptr::null_mut() }
    }

    fn text(text: &str) -> (u16, i32, Medium) {
        let wide: Vec<u8> = platform::wide(text).iter().flat_map(|c| c.to_le_bytes()).collect();
        (CF_UNICODETEXT, -1, global(&wide))
    }

    /// `DROPFILES` with wide paths, as Explorer gives them.
    fn hdrop(paths: &[&str]) -> (u16, i32, Medium) {
        let mut bytes = [20u32, 0, 0, 0, 1].iter().flat_map(|n| n.to_le_bytes()).collect::<Vec<u8>>();
        for path in paths {
            bytes.extend(platform::wide(path).iter().flat_map(|c| c.to_le_bytes()));
        }
        bytes.extend([0, 0]);
        (CF_HDROP, -1, global(&bytes))
    }

    /// A `FILEGROUPDESCRIPTORW` of `(name, folder, size)`.
    fn descriptors(files: &[(&str, bool, Option<u64>)]) -> Vec<u8> {
        let mut bytes = (files.len() as u32).to_le_bytes().to_vec();
        for (name, folder, size) in files {
            let mut d = vec![0u8; DESCRIPTOR];
            let mut flags = 0;
            if *folder {
                flags |= FD_ATTRIBUTES;
                d[ATTRIBUTES_AT..ATTRIBUTES_AT + 4].copy_from_slice(&FILE_ATTRIBUTE_DIRECTORY.to_le_bytes());
            }
            if let Some(size) = size {
                flags |= FD_FILESIZE;
                d[SIZE_AT..SIZE_AT + 4].copy_from_slice(&((size >> 32) as u32).to_le_bytes());
                d[SIZE_AT + 4..SIZE_AT + 8].copy_from_slice(&(*size as u32).to_le_bytes());
            }
            d[FLAGS_AT..FLAGS_AT + 4].copy_from_slice(&flags.to_le_bytes());
            for (i, c) in name.encode_utf16().enumerate() {
                d[NAME_AT + 2 * i..NAME_AT + 2 * i + 2].copy_from_slice(&c.to_le_bytes());
            }
            bytes.extend(d);
        }
        bytes
    }

    /// What the handler saw of a drop: whether its files were held, and
    /// their paths.
    type Seen = (bool, Result<Vec<PathBuf>, Failure>);

    /// What a drop of `data` on a target that takes it gave: the effect on
    /// entering, the effect of the drop, and the paths — `.pdf` files only,
    /// the held ones saved into `dir`.
    fn drop_on(data: *mut DataObject, dir: &Path) -> (u32, u32, Option<Seen>) {
        let seen = Rc::new(RefCell::new(None));
        let (heard, dir) = (Rc::clone(&seen), dir.to_path_buf());
        let mut target = Target::new(Box::new(move |drag| {
            if let Drag::Drop(dropped) = drag {
                *heard.borrow_mut() = Some((dropped.held(), dropped.paths(|name| name.ends_with(".pdf"), Some(&dir))));
            }
            true
        }));
        let (mut entered, mut dropped) = (DROPEFFECT_COPY | DROPEFFECT_MOVE, DROPEFFECT_COPY | DROPEFFECT_MOVE);
        unsafe {
            drag_enter(&mut target, data, 0, Point { x: 1, y: 2 }, &mut entered);
            drag_drop(&mut target, data, 0, Point { x: 1, y: 2 }, &mut dropped);
        }
        let seen = seen.borrow_mut().take();
        (entered, dropped, seen)
    }

    /// A program holding files, as e-mail programs offer them: each file's
    /// contents by its index — which the shell's own data object ignores
    /// (measured: the last one set came for every index).
    #[repr(C)]
    struct Holder {
        vtbl: &'static HolderVtbl,
        /// Format, index (-1: any), contents, as a stream or not.
        items: Vec<(u16, i32, Vec<u8>, bool)>,
    }

    #[repr(C)]
    struct HolderVtbl {
        unused: [*const c_void; 3],
        get_data: unsafe extern "system" fn(*const Holder, *const FormatEtc, *mut Medium) -> HResult,
        get_data_here: *const c_void,
        query_get_data: unsafe extern "system" fn(*const Holder, *const FormatEtc) -> HResult,
    }

    // SAFETY: only read; the pointers in it are never followed.
    unsafe impl Sync for HolderVtbl {}

    static HOLDER_VTBL: HolderVtbl =
        HolderVtbl { unused: [std::ptr::null(); 3], get_data: holder_get, get_data_here: std::ptr::null(), query_get_data: holder_query };

    impl Holder {
        fn find(&self, format: &FormatEtc) -> Option<&(u16, i32, Vec<u8>, bool)> {
            self.items.iter().find(|(f, index, ..)| *f == format.format && (*index == -1 || *index == format.index))
        }
    }

    unsafe extern "system" fn holder_get(this: *const Holder, format: *const FormatEtc, medium: *mut Medium) -> HResult {
        let Some((_, _, bytes, as_stream)) = (*this).find(&*format) else { return E_NOINTERFACE };
        // Written, not assigned: what was there is not a medium to release.
        medium.write(if *as_stream { stream(bytes) } else { global(bytes) });
        S_OK
    }

    unsafe extern "system" fn holder_query(this: *const Holder, format: *const FormatEtc) -> HResult {
        if (*this).find(&*format).is_some() { S_OK } else { E_NOINTERFACE }
    }

    #[test]
    fn the_files_of_a_drop_come_before_its_text() {
        let dir = std::env::temp_dir();
        let data = Data::new(vec![text("a.pdf b.pdf"), hdrop(&[r"C:\Docs\a.pdf", r"D:\Scans\b.pdf"])]);
        let (entered, dropped, seen) = drop_on(data.0, &dir);
        assert_eq!((entered, dropped), (DROPEFFECT_COPY, DROPEFFECT_COPY), "a copy, never a move");
        let (held, paths) = seen.expect("dropped");
        assert!(!held);
        assert_eq!(paths, Ok(vec![PathBuf::from(r"C:\Docs\a.pdf"), PathBuf::from(r"D:\Scans\b.pdf")]));
        // Text alone is no file: refused, and the handler never asked.
        let (entered, dropped, seen) = drop_on(Data::new(vec![text(r"C:\Docs\a.pdf")]).0, &dir);
        assert_eq!((entered, dropped, seen.is_none()), (DROPEFFECT_NONE, DROPEFFECT_NONE, true));
    }

    #[test]
    fn files_a_program_holds_are_saved_safely_first() {
        let dir = std::env::temp_dir().join(format!("qd_dropped_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("dir");
        let files = [(r"..\..\climb.pdf", false, Some(8)), ("Scans", true, None), (r"Scans\b.pdf", false, None), ("notes.txt", false, Some(5))];
        let formats = Formats::new();
        let mut holder = Holder {
            vtbl: &HOLDER_VTBL,
            items: vec![
                (formats.descriptor, -1, descriptors(&files), false),
                // A memory block may be longer than the file it holds.
                (formats.contents, 0, b"%PDF-1.7 and more".to_vec(), false),
                (formats.contents, 2, b"%PDF-1.4 b".to_vec(), true),
                (formats.contents, 3, b"notes".to_vec(), false),
            ],
        };
        let held = std::ptr::from_mut(&mut holder).cast::<DataObject>();
        let (_, dropped, seen) = drop_on(held, &dir);
        assert_eq!(dropped, DROPEFFECT_COPY);
        let (was_held, paths) = seen.expect("dropped");
        assert!(was_held);
        // Never outside the folder; the folder and the unwanted file not saved.
        assert_eq!(paths, Ok(vec![dir.join("climb.pdf"), dir.join("b.pdf")]));
        assert_eq!(std::fs::read(dir.join("climb.pdf")).expect("saved"), b"%PDF-1.7");
        assert_eq!(std::fs::read(dir.join("b.pdf")).expect("saved"), b"%PDF-1.4 b");
        let mark = dir.join("b.pdf:Zone.Identifier");
        assert_eq!(std::fs::read_to_string(mark).expect("marked"), "[ZoneTransfer]\r\nZoneId=3\r\n");
        // Again: never over what is there.
        let (_, _, seen) = drop_on(held, &dir);
        assert_eq!(seen.expect("dropped").1, Ok(vec![dir.join("climb (2).pdf"), dir.join("b (2).pdf")]));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_broken_descriptor_tells_no_more_than_it_holds() {
        let one = descriptors(&[("a.pdf", false, Some(1 << 33))]);
        assert_eq!(held_files(&one), [Held { name: "a.pdf".into(), folder: false, size: Some(1 << 33) }]);
        let mut more = one.clone();
        more[0] = 9; // nine told, one there
        assert_eq!(held_files(&more).len(), 1);
        assert_eq!(held_files(&one[..one.len() - 1]), []);
        assert_eq!(held_files(&[]), []);
        // A name filling the whole field, with no end mark.
        let mut long = descriptors(&[("x", false, None)]);
        long[4 + NAME_AT..].fill(b'y');
        assert_eq!(held_files(&long)[0].name.chars().count(), 260);
    }
}
