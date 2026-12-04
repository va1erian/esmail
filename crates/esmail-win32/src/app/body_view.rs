//! The reading pane on lazywebview (`win32ui-webview`).

use win32ui::prelude::*;
pub use win32ui_webview::ImageFetcher;
use win32ui_webview::{ColorScheme, WebView, WebViewEvent};

use esmail_win32::core_glue::links::{ATTACHMENT_SCHEME, RECONNECT_SCHEME};

use super::Msg;

/// esMail's own link schemes, which the header block and notices use. The view
/// hands clicks on them to `Msg::Link` like web and mail links, so
/// `core_glue::links::classify` decides every click; the sanitiser keeps them
/// out of a message's own links.
const INTERNAL_SCHEMES: [&str; 2] = [ATTACHMENT_SCHEME, RECONNECT_SCHEME];

pub struct BodyView {
    view: WebView<Msg>,
}

impl BodyView {
    /// Creates the view, empty until the first `load`; frames arrive as
    /// `Msg::Frame`, clicked links as `Msg::Link`, and what the view could not
    /// do as `Msg::LinkRefused` and `Msg::ViewFailed`.
    pub fn new(ui: &mut Ui<Msg>) -> win32ui::Result<BodyView> {
        let view = WebView::new(
            ui,
            String::new(),
            || Msg::Frame,
            |event| {
                Some(match event {
                    WebViewEvent::LinkClicked(href) => Msg::Link(href),
                    WebViewEvent::LinkRefused(shown) => Msg::LinkRefused(shown),
                    WebViewEvent::RenderFailed(reason) => Msg::ViewFailed(reason),
                })
            },
        )?;
        let listed = view.set_link_schemes(&INTERNAL_SCHEMES);
        debug_assert!(listed.is_ok(), "{listed:?}");
        Ok(BodyView { view })
    }

    pub fn load(&self, html: String) {
        self.view.load(html);
    }

    pub fn set_background(&self, color: Color) {
        self.view.set_background(color);
    }

    /// What `@media (prefers-color-scheme)` sees: dark only when esMail shows
    /// the page on its dark palette, so a message shown as written (on white)
    /// keeps its light design.
    pub fn set_dark(&self, dark: bool) {
        self.view.set_color_scheme(if dark { ColorScheme::Dark } else { ColorScheme::Light });
    }

    pub fn set_image_fetcher(&self, fetcher: Option<ImageFetcher>) {
        self.view.set_image_fetcher(fetcher);
    }

    pub fn is_ready(&self) -> bool {
        self.view.is_ready()
    }

    pub fn invalidate(&self) {
        self.view.invalidate();
    }
}

impl AsControl for BodyView {
    fn control(&self) -> &Control {
        self.view.control()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use esmail_win32::core_glue::links::{open_href, reconnect_href, save_all_href, save_href};
    use win32ui_webview::LinkSchemes;

    #[test]
    fn the_view_hands_on_esmails_own_links_and_no_other_scheme() {
        let schemes = LinkSchemes::new(&INTERNAL_SCHEMES).expect("scheme names");
        for href in [save_href(2), open_href(0), save_all_href(), reconnect_href(1)] {
            assert_eq!(schemes.target(&href), Some(href.as_str()));
        }
        for href in ["ftp://example.com/", "javascript:alert(1)", "file:///c"] {
            assert_eq!(schemes.target(href), None, "{href}");
        }
    }
}
