//! Whether a newer QpdfDesk is out — looked for only when the user agreed to
//! it, at most once a day, or on "Check now" in About.
//!
//! The project's `/releases/latest` redirects to its newest release, never a
//! draft or a pre-release: `…/releases/tag/v1.2.0`. One `HEAD` of it, the
//! redirect not followed, gives the version in a header — no page, no API, no
//! token (measured 2026-10-23: 109 B sent, 5.2 KB of headers back, about
//! 9 KB with the TLS handshake). The answer counts only in that exact shape
//! and is never shown as received; the page opened is the fixed
//! [`LATEST_PAGE`].

use std::time::{SystemTime, UNIX_EPOCH};

use crate::platform;

/// The project's page: `repository` of `Cargo.toml`, which `build.rs` lets
/// in only as an https:// address.
pub const REPOSITORY: &str = env!("CARGO_PKG_REPOSITORY");

/// The newest release's page, for the browser.
pub const LATEST_PAGE: &str = concat!(env!("CARGO_PKG_REPOSITORY"), "/releases/latest");

/// How often the check at start runs, at most.
const INTERVAL_SECS: u64 = 24 * 60 * 60;

pub use crate::core::qpdf::Version;

/// This program's version (0.0.0 if `Cargo.toml` ever had another form: then
/// every release is newer, which a test rules out).
fn current() -> Version {
    Version::parse(env!("CARGO_PKG_VERSION")).unwrap_or(Version(0, 0, 0))
}

/// The version a redirect to `location` names: only a release page of this
/// project, `…/releases/tag/v1.2.3`; `None` for anything else.
pub fn version_in(location: &str) -> Option<Version> {
    Version::parse(location.strip_prefix(REPOSITORY)?.strip_prefix("/releases/tag/v")?)
}

/// The version dev builds pretend to be (`QD_UPDATE_AS=0.9.0`), to see a
/// newer release found: compared with instead of this program's, and the
/// check at start is always due.
fn pretended() -> Option<Version> {
    #[cfg(debug_assertions)]
    if let Some(version) = std::env::var("QD_UPDATE_AS").ok().and_then(|v| Version::parse(&v)) {
        return Some(version);
    }
    None
}

/// `latest` when it is newer than this program — after an update, the one
/// remembered is not.
pub fn newer(latest: Option<Version>) -> Option<Version> {
    let running = pretended().unwrap_or_else(current);
    latest.filter(|latest| *latest > running)
}

/// The newest release; `None` when it cannot be told — no connection, a
/// proxy that wants a password, any other answer. Blocks for up to a few
/// seconds: never on the UI thread. Dev builds can ask another host
/// (`QD_UPDATE_HOST=127.0.0.1`) to see the check fail.
pub fn latest() -> Option<Version> {
    let (host, path) = host_and_path()?;
    #[cfg(debug_assertions)]
    if let Ok(host) = std::env::var("QD_UPDATE_HOST") {
        return ask(&host, path);
    }
    ask(host, path)
}

/// The newest release, as `https://{host}{path}` redirects to it.
fn ask(host: &str, path: &str) -> Option<Version> {
    let agent = format!("QpdfDesk/{}", env!("CARGO_PKG_VERSION"));
    platform::https_redirect(host, path, &agent).as_deref().and_then(version_in)
}

/// The host of [`LATEST_PAGE`] (`github.com`) and its path.
fn host_and_path() -> Option<(&'static str, &'static str)> {
    let rest = LATEST_PAGE.strip_prefix("https://")?;
    Some(rest.split_at(rest.find('/')?))
}

/// Whether the check at start is due, the last one made at `last`.
pub fn due(last: Option<u64>) -> bool {
    pretended().is_some() || due_at(last, now())
}

/// Never made, made a day ago or more, or "in the future" (the clock was
/// set back).
fn due_at(last: Option<u64>, now: u64) -> bool {
    last.is_none_or(|last| now < last || now - last >= INTERVAL_SECS)
}

/// Seconds since 1970, by the system clock.
pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_numbers_not_text() {
        let v = |text| Version::parse(text).expect(text);
        assert!(v("1.10.0") > v("1.9.0"));
        assert!(v("2.0.0") > v("1.99.99"));
        assert!(v("1.0.1") > v("1.0.0"));
        assert_eq!(v("1.0.0"), v("1.0.0"));
        assert_eq!(v("10.20.30").to_string(), "10.20.30");
        for bad in ["", "1", "1.0", "1.0.0.0", "1.0.0-beta", "v1.0.0", "01.0.0", "1.00.0", "-1.0.0", "+1.0.0", "1.0.0 ", "1..0", "1234567890.0.0", "1.0.x", "１.0.0"] {
            assert_eq!(Version::parse(bad), None, "{bad:?}");
        }
        assert_eq!(current().to_string(), env!("CARGO_PKG_VERSION"), "Cargo.toml's version is x.y.z");
    }

    #[test]
    fn only_a_newer_release_is_news() {
        let current = current();
        assert_eq!(newer(None), None);
        assert_eq!(newer(Some(current)), None);
        assert_eq!(newer(Some(Version(0, 0, 1))), None);
        let next = Version(current.0, current.1, current.2 + 1);
        assert_eq!(newer(Some(next)), Some(next));
    }

    #[test]
    fn only_a_release_page_of_this_project_names_a_version() {
        assert_eq!(REPOSITORY, "https://github.com/kamilglow/QpdfDesk");
        assert_eq!(LATEST_PAGE, "https://github.com/kamilglow/QpdfDesk/releases/latest");
        assert_eq!(host_and_path(), Some(("github.com", "/kamilglow/QpdfDesk/releases/latest")));
        // As GitHub answered on 2026-10-23.
        assert_eq!(version_in("https://github.com/kamilglow/QpdfDesk/releases/tag/v1.0.0"), Some(Version(1, 0, 0)));
        for other in [
            "https://github.com/kamilglow/QpdfDesk/releases/tag/1.0.0",
            "https://github.com/kamilglow/QpdfDesk/releases/tag/v1.0.0-rc1",
            "https://github.com/kamilglow/QpdfDesk/releases/tag/v1.0.0/x",
            "https://github.com/kamilglow/QpdfDesk/releases",
            "https://github.com/kamilglow/QpdfDeskX/releases/tag/v9.0.0",
            "https://github.com/other/QpdfDesk/releases/tag/v9.0.0",
            "http://github.com/kamilglow/QpdfDesk/releases/tag/v9.0.0",
            "https://evil.example/https://github.com/kamilglow/QpdfDesk/releases/tag/v9.0.0",
            "/kamilglow/QpdfDesk/releases/tag/v9.0.0",
            "",
        ] {
            assert_eq!(version_in(other), None, "{other}");
        }
    }

    #[test]
    fn the_check_at_start_runs_at_most_once_a_day() {
        let day = INTERVAL_SECS;
        assert!(due_at(None, 1_000_000));
        assert!(!due_at(Some(1_000_000), 1_000_000 + day - 1));
        assert!(due_at(Some(1_000_000), 1_000_000 + day));
        assert!(due_at(Some(1_000_000), 999_999), "the clock went back");
        assert!(!due(Some(now())));
        assert!(now() > 1_760_000_000);
    }

    #[test]
    fn no_connection_is_no_answer() {
        // Nothing listens on the local machine's HTTPS port: refused at once.
        let started = std::time::Instant::now();
        assert_eq!(ask("127.0.0.1", "/kamilglow/QpdfDesk/releases/latest"), None);
        assert!(started.elapsed().as_secs() < 30);
    }
}
