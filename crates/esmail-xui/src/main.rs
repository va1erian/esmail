//! `esmail-xui`: esMail on xui, drawn with Direct2D (`xui-d2d`), its reading
//! pane laid out and painted by Blitz (`xui-blitz`) instead of litehtml. A
//! port of the LazyOS Mail window; `app/` is the window. On other targets this
//! is an empty program so the workspace still builds there.
//!
//! `esmail-xui mailto:...` opens a new message to the link's address;
//! `--select ROW` opens that row of the first folder once it shows.

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[cfg(windows)]
mod app;

/// The window's size, in design units: three panes need the width.
#[cfg(windows)]
const WINDOW: (i32, i32) = (1000, 620);

#[cfg(windows)]
fn main() {
    env_logger::init();
    let select = select_arg(std::env::args());
    let link = app::mailto::from_args(std::env::args());
    let config = esmail::config::Config::load();
    let launched = xui_core::app("esMail")
        .size(WINDOW.0, WINDOW.1)
        .backend(std::rc::Rc::new(xui_d2d::D2dBackend::new()))
        .run(move |ui| {
            let mut mail = app::Mail::build(ui, config, select)?;
            if let Some(link) = &link {
                mail.compose_mailto(ui, link);
            }
            Ok(mail)
        });
    if let Err(error) = launched {
        log::error!("esMail stopped: {error}");
        std::process::exit(1);
    }
}

/// The row `--select ROW` names.
#[cfg(windows)]
fn select_arg(mut args: impl Iterator<Item = String>) -> Option<usize> {
    args.find(|arg| arg == "--select")?;
    args.next()?.parse().ok()
}

#[cfg(not(windows))]
fn main() {}
