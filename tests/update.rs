//! The update check against the real GitHub — online, so not part of a plain
//! `cargo test`: `cargo test --test update -- --ignored`.

use qpdf_desk::update::{self, Version};

#[test]
#[ignore = "goes online"]
fn github_names_the_newest_release() {
    let latest = update::latest().expect("an answer from GitHub");
    assert!(latest >= Version(1, 0, 0), "{latest}");
}
