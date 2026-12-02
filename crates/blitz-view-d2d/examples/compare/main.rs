//! Entry point for the `compare` example; the body lives in `app.rs` so the
//! file still has a `main` on non-Windows targets, where the library is empty.

#[cfg(windows)]
mod app;
#[cfg(windows)]
mod bench;
#[cfg(windows)]
#[path = "../../../esmail-xui/src/app/blitz_fixes.rs"]
mod blitz_fixes;
#[cfg(windows)]
mod host;

#[cfg(windows)]
fn main() {
    app::main();
}

#[cfg(not(windows))]
fn main() {}
