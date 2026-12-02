//! Shows an HTML file, or the HTML body of an `.eml` message, in a Blitz view
//! filling an xui-d2d window as the reading pane shows it (with its Blitz
//! stop-gaps): the counterpart of `litehtml-view-d2d`'s `view` example, so the
//! two engines can be compared on the same page (render time, binary size,
//! memory) apart from the rest of the app.
//!
//! ```text
//! cargo run -p esmail-xui --release --example blitz_view -- crates/esmail/tests/fixtures/meilleurtaux.eml
//! ```

#[cfg(windows)]
#[path = "../src/app/blitz_fixes.rs"]
mod blitz_fixes;

#[cfg(windows)]
mod demo {
    use std::rc::Rc;

    use xui_blitz::{BlitzView, BlitzViewEvent};
    use xui_core::app::{App, Ui};
    use xui_core::arrange::{Handle, LayoutExt, build, column};
    use xui_core::{Color, Rect};

    use crate::blitz_fixes::COLLAPSED_BORDER_FIX;

    /// The window's size in design units, as `litehtml-view-d2d`'s example.
    const WINDOW: (i32, i32) = (700, 900);

    #[derive(Clone)]
    enum Msg {
        Frame,
        Loaded,
    }

    struct Viewer {
        view: Rc<BlitzView<Msg>>,
        /// The page, loaded on the first frame: by then the view has its size.
        /// A page given to the builder is styled at a zero viewport first, and
        /// Blitz keeps table boxes built under `@media (max-width: ...)` rules
        /// that stop matching once the real width arrives.
        pending: Option<String>,
    }

    impl App for Viewer {
        type Msg = Msg;

        fn update(&mut self, msg: Msg, _ui: &mut Ui<Msg>) {
            match msg {
                Msg::Frame => {
                    self.view.update();
                    if let Some(html) = self.pending.take() {
                        self.view.load_html(format!("{COLLAPSED_BORDER_FIX}{html}"), "about:blank");
                    }
                }
                Msg::Loaded => eprintln!("view: loaded"),
            }
        }
    }

    pub fn main() {
        let Some(path) = std::env::args().nth(1) else {
            eprintln!("usage: blitz_view <file.html|file.eml>");
            std::process::exit(2);
        };
        let html = match load(&path) {
            Ok(html) => html,
            Err(error) => {
                eprintln!("view: {error}");
                std::process::exit(1);
            }
        };
        let launched = xui_core::app("esmail-xui view")
            .size(WINDOW.0, WINDOW.1)
            .backend(Rc::new(xui_d2d::D2dBackend::new()))
            .run(move |ui| {
                let view = Handle::default();
                let make = |ui: &Ui<Msg>| {
                    BlitzView::builder(
                        || Msg::Frame,
                        |event| matches!(event, BlitzViewEvent::LoadingChanged(false)).then_some(Msg::Loaded),
                    )
                    .background(Color::rgb(255, 255, 255))
                    .build(ui, Rect::default())
                };
                ui.root(column().child(build(make).bind(&view).fill(1)))?;
                Ok(Viewer {
                    view: view.get(),
                    pending: Some(html),
                })
            });
        if let Err(error) = launched {
            eprintln!("view failed: {error}");
            std::process::exit(1);
        }
    }

    fn load(path: &str) -> Result<String, String> {
        let bytes = std::fs::read(path).map_err(|e| format!("cannot read {path}: {e}"))?;
        if !path.ends_with(".eml") {
            return String::from_utf8(bytes).map_err(|e| format!("{path} is not UTF-8 HTML: {e}"));
        }
        let parsed = mailparse::parse_mail(&bytes).map_err(|e| format!("cannot parse {path}: {e}"))?;
        find_html(&parsed).ok_or_else(|| format!("{path} has no text/html body"))
    }

    fn find_html(part: &mailparse::ParsedMail<'_>) -> Option<String> {
        if part.ctype.mimetype == "text/html" {
            return part.get_body().ok();
        }
        part.subparts.iter().find_map(find_html)
    }
}

#[cfg(windows)]
fn main() {
    demo::main();
}

#[cfg(not(windows))]
fn main() {}
