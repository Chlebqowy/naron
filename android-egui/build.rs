//! `NARON_COMMIT`: the commit a build is based on, for Naron Testing's About page.

use std::process::Command;

fn git(args: &[&str]) -> Option<String> {
    let out = Command::new("git").args(args).output().ok().filter(|o| o.status.success())?;
    Some(String::from_utf8(out.stdout).ok()?.trim().to_owned())
}

fn main() {
    // Commits and staging, then what goes into the app besides this crate's own sources.
    for path in ["build.rs", "Cargo.toml", "src", "../.git/HEAD", "../.git/logs/HEAD", "../.git/index", "../bridge", "../core/naron-core/src", "../core/naron-proto/src", "../android/app/src/native/java"] {
        if std::path::Path::new(path).exists() {
            println!("cargo:rerun-if-changed={path}");
        }
    }
    // Empty without git (a source archive).
    let commit = git(&["rev-parse", "--short=10", "HEAD"]).unwrap_or_default();
    let changed = git(&["status", "--porcelain", "--untracked-files=no", ".."]).is_some_and(|s| !s.is_empty());
    println!("cargo:rustc-env=NARON_COMMIT={commit}{}", if changed && !commit.is_empty() { "+" } else { "" });
}
