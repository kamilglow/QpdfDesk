# Changelog

All notable changes to QpdfDesk. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the project uses [Semantic Versioning](https://semver.org/).

## [1.1.0] - 2026-12-06

### Changed
- **Protection › Unlock** also lifts the limits a file can have without any encryption: Adobe Reader's usage rights and the signature flags of its form. Such a file used to come out unchanged. Digital signatures stop being valid; how they look stays.
- About describes QpdfDesk as the project page does, and shows one address, the project's page, as a link to click.
- The options of Pages line up: the pages field, *Arrange pages…* and the pages to rotate are one width.
- **The file list draws only the rows in view**, straight from the files as they are. Sorting, removing, moving and selecting many files is several times faster, and a check of many files takes less of the processor. The list looks as before.
- QPDF installed by its own installer since 12.4.3 (`Program Files\qpdf`) is looked for first; one left by an older installer beside it (`Program Files\qpdf 12.4.2`) only if there is none, and is then reported as too old.
- **QPDF 12.4.3 or newer is needed.** It fixes two security flaws of 12.4.0–12.4.2 (a heap overflow reading some compressed streams, memory exhausted by a damaged linearized file) and whole parts of a PDF lost to a repeated key.
- **Protection** starts at *Unlock* — what most files need — and lists it first; *Lock* is the second choice.
- **Files dragged from any program**, not only Explorer: a file manager that offers the files' names as text too gave its text instead of the files. A file only an e-mail program holds — an attachment — is saved to Downloads first (marked as coming from the Internet, never over a file there), so its result lands next to it. A drop is always a copy: the program it comes from never deletes what was dropped.

### Added
- With no QPDF, or only one too old or not working, the empty list shows a link to QPDF's page of its newest release under what is wrong.
- **Forms & annotations › Flatten** takes an empty form field with no look of its own off the page too — QPDF alone leaves it there, silently. A field with a value but no look still stays: the file's status then reads "Done, 1 field left" instead of "Done", and the status line says why. The other fields keep the look they have.
- A file done with warnings shows the first of them, in QPDF's words, in the status line when its row is selected. A warning QPDF gave while checking the result names the result, not the temporary file it was checked as.
- **Update check, only if you agree.** The first start asks whether to check for newer versions (`check_updates=yes|no` in `settings.txt`). With a yes, QpdfDesk asks GitHub once a day, in the background, which release is the newest; a newer one shows as a link under the steps, to its page. About (F1) turns the check on or off and has *Check now*. Nothing is downloaded or installed.

### Security
- QpdfDesk goes online only for the update check, and only after a yes; with a no it keeps nothing GitHub said. The check is one `HEAD` request to the project's `/releases/latest` page over HTTPS through Windows' own WinHTTP (Windows checks the certificate), with no cookies, no credentials and no redirect followed. Only the version in the answer's `Location` header is read, and only in the exact form of a release of this project. The page opened is always the fixed `/releases/latest`. GitHub sees the IP address and the program's version (`QpdfDesk/1.1.0`); nothing else is sent. No token or key is in the program.

### Fixed
- About, the read-me files and README name both authors of QPDF: Jay Berkenbilt and Manfred Holger.

### Known limitations
- A damaged file whose trailer has no `/Size` fails Optimization when object streams are generated (the default): QPDF (12.4.3 too) writes a result that cannot be opened, so it is not kept. Set Advanced › Object streams to Disable or Preserve, or use Repair (no step): the result is kept, with warnings.

### Measured
- Program file: 1,463 KB (the update check: about +10 KB, the new file list: +20 KB, drops from any program: +9 KB, empty fields in Flatten: +14 KB); the ZIP 692 KB.
- The file list with 10,000 files: the window never waited longer than 16 ms — adding them (also with long names), checking them, sorting, scrolling. While the files are probed or checked, QpdfDesk itself takes about a third less processor time than with the list before. Flatten looks for a file's fields before and after: 0.15 s each on a file of 10,000 pages.
- The update check: about 9 KB on the network (109 B sent), under a second. The window never waited for it longer than 14 ms, also with no connection; closing while it waits takes 50 ms. Memory at idle: 4.4 MB (+0.05 MB, the WinHTTP library); after a check, until the app closes, 5.6 MB (Windows keeps its network threads). Processor use while idle: none, after a check too.

## [1.0.0] - 2026-10-16

The first public release.

### Added
- **A list of PDF files:** drag files or whole folders onto it (up to 10,000 files); the list is outlined while a drag is over it. A file field takes a dropped path too: the PDF of Stamp / background, the files to attach, the folder of the results — one where only one fits. The list keeps the order files were added in — it is the order of a merge — and can be reordered, sorted by name, or cleared. A header names its columns; a name takes the room it needs, and one too long for it is cut in the middle, so its end stays in view. Adding a large folder can be stopped with Cancel or Esc.
- **Steps, run as one QPDF call per result:**
  - **Pages** — keep, delete or reverse pages and rotate them; each file on its own, or every file merged into one or mixed page by page (a scan of the odd pages and one of the even pages). *Arrange pages…* gives a file pages of its own — removed and reordered, by number or page label — in place of the ones chosen for all.
  - **Stamp / background** — the pages of another PDF on top of the pages or under them: its page 1 on each page, its pages in order, or its pages in turn (one background for odd pages, another for even ones) — on every page or on the pages typed.
  - **Forms & annotations** — flatten them into the page, or remove the form and keep the fields' look.
  - **Attachments** — embed files, or remove the ones a file has.
  - **Privacy** — remove the document info and XMP metadata, a document ID made from the content; in Advanced, the structure tree and page labels.
  - **Optimization** — lossless (images untouched), or smaller with images re-encoded as JPEG: the JPEGs a file has stay as they are, unless a quality is set, which compresses them again; "Keep original if not smaller".
  - **Protection** — lock with a password (AES-256, with the usual permissions), or unlock: no password, no restrictions.
  - **Output** — always on: the folder and name of the results, split into files of N pages, fast web view.
  - Every start begins with no step chosen; then the Start button says Repair and repairs each file. The options of a step switched off are grey.
- **Results are safe:** each is written next to its original (or in a chosen folder) as `name (step).pdf`, checked with `qpdf --check` and its page count before it gets its name, and never written over an existing file. The original is never changed.
- **Check** (QPDF's own check of the selected or of every file, with a report to save), **Info** (what a file holds: pages, PDF version, encryption, forms, bookmarks, page labels, metadata, attachments), and pulling attachments out of a file.
- **Profiles:** named sets of the steps chosen and their options — nothing of a step left off; `*` after the profile's name shows the panel was changed in a way that changes the result.
- **Command…** shows the `qpdf` command that makes the selected file's result, ready for cmd.exe, with every password masked.
- Several files at once (half the processor's logical cores, at most 4), and a background look at every added file: page count, password needed.
- Light and dark theme, following Windows. About in the title bar's menu and on F1. The window's icon is drawn at the size Windows asks for, so it stays sharp on the taskbar at any display scale.
- **Ready for translations:** every text the window shows comes from a catalog compiled into the program (`lang/en.txt`; English for now). The window speaks the language of Windows when it has it, else English; `language=` in `settings.txt` chooses one. Profiles keep each drop-down by a fixed name, so a new wording or language keeps what was saved.

### Security
- QPDF is started by its full path only. Every argument, passwords included, goes to it through stdin, never on the command line.
- Passwords stay in memory only, are wiped when no longer needed, and are never saved, shown, copied or reported.
- DLLs are loaded from System32 only.
- Every QPDF process runs below normal priority inside one Windows job: a combined memory limit, a watchdog for a process that hangs, and nothing left running when the app closes. QPDF's own safety limits are always on.
- Attachment names from a PDF are made safe before anything is written, and every extracted file gets the "downloaded from the internet" mark.
- Text from PDFs and file names is shown without control or direction-changing characters.
- No network access, no telemetry, no log files.

### Known limitations
- A merge keeps no bookmarks (QPDF builds it from an empty document); page labels and form fields are kept. Nor do the parts of a split file.
- QpdfDesk does not accept a path longer than 259 characters.
- Optimization › Smaller re-encodes images but never lowers their resolution. JPEG keeps the colour at half the resolution (4:2:0), which QPDF offers no way to change: for exact colours, use Lossless.
- On FAT or exFAT drives extracted attachments cannot get the "downloaded from the internet" mark.

### Measured
- Program file: 1,402 KB; the ZIP 665 KB. Memory: 4.3 MB idle (private working set). Processor use while idle: none (0 ms in 20 s). Start to window: 79–91 ms (361 ms the first time a new build runs).
- 10,000 files on the list: no pause of the window longer than 31 ms while they are added (long names, cut to their column), 27 ms when a batch of them starts, 30 ms when they are sorted by name.
- QPDF itself: 13–36 MB of memory at its peak on the test files (a 100 MB file included); 32 copies of the QPDF manual took 26.6 s one at a time, 12.7 s two at a time, 8.8 s four at a time.
