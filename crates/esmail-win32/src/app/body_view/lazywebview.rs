//! The reading pane on lazywebview (`win32ui-webview`).

use std::hash::{BuildHasher, RandomState};

use lazywebview::ColorScheme;
use win32ui::prelude::*;
use win32ui_webview::{WebView, WebViewEvent};

use esmail_win32::core_glue::links::{ATTACHMENT_SCHEME, RECONNECT_SCHEME};

use super::super::Msg;
use super::ImageFetcher;

/// esMail's own link schemes, which the header block and notices use.
const INTERNAL_SCHEMES: [&str; 2] = [ATTACHMENT_SCHEME, RECONNECT_SCHEME];

pub struct BodyView {
    view: WebView<Msg>,
    links: InternalLinks,
}

impl BodyView {
    /// Creates the view showing `html`; frames arrive as `Msg::Frame` and
    /// clicked links as `Msg::Link`.
    pub fn new(ui: &mut Ui<Msg>, html: String) -> win32ui::Result<BodyView> {
        let links = InternalLinks::new();
        let carrier = links.clone();
        let view = WebView::new(
            ui,
            links.carry(html),
            || Msg::Frame,
            move |event| match event {
                WebViewEvent::LinkClicked(href) => Some(Msg::Link(carrier.restore(href))),
            },
        )?;
        Ok(BodyView { view, links })
    }

    pub fn load(&self, html: String) {
        self.view.load(self.links.carry(html));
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

/// Carries esMail's own links through the view, which only reports clicks on
/// `http`, `https`, `mailto` and `tel` links. Until win32ui-webview lets the
/// host vet the schemes itself, an internal link is sent in as a `tel:` link
/// behind a per-run random prefix and turned back on the way out, so
/// `core_glue::links::classify` still decides every click. The sanitiser keeps
/// `tel:` links in a message, so the prefix is random to stop a message forging
/// one; and should a carried link ever leak unrestored, `classify` refuses
/// `tel:`.
#[derive(Clone)]
struct InternalLinks {
    prefix: String,
}

impl InternalLinks {
    fn new() -> InternalLinks {
        InternalLinks { prefix: format!("tel:esmail-{:016x}/", RandomState::new().hash_one(0u8)) }
    }

    /// `html` with each internal link's `href` behind the prefix.
    fn carry(&self, mut html: String) -> String {
        for scheme in INTERNAL_SCHEMES {
            let href = format!("href=\"{scheme}:");
            if html.contains(&href) {
                html = html.replace(&href, &format!("href=\"{}{scheme}:", self.prefix));
            }
        }
        html
    }

    /// The link a clicked `href` stands for.
    fn restore(&self, href: String) -> String {
        match href.strip_prefix(&self.prefix) {
            Some(internal) => internal.to_string(),
            None => href,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use esmail_win32::core_glue::links::{LinkAction, classify, reconnect_href, save_href};

    #[test]
    fn internal_links_survive_the_round_trip() {
        let links = InternalLinks::new();
        let html = links.carry(format!("<a href=\"{}\">Save</a><a href=\"{}\">Reconnect</a>", save_href(2), reconnect_href(1)));
        let carried: Vec<&str> = html.split("href=\"").skip(1).map(|rest| &rest[..rest.find('"').unwrap()]).collect();
        assert!(carried.iter().all(|href| href.starts_with("tel:")), "{carried:?}");
        assert_eq!(classify(&links.restore(carried[0].to_string())), LinkAction::SaveAttachment(2));
        assert_eq!(classify(&links.restore(carried[1].to_string())), LinkAction::Reconnect(1));
    }

    #[test]
    fn other_links_pass_unchanged() {
        let links = InternalLinks::new();
        let html = "<a href=\"https://example.com/\">x</a><a href=\"tel:123\">y</a>".to_string();
        assert_eq!(links.carry(html.clone()), html);
        assert_eq!(links.restore("https://example.com/".to_string()), "https://example.com/");
        assert_eq!(links.restore("tel:123".to_string()), "tel:123");
    }

    #[test]
    fn a_carrier_from_another_run_is_refused() {
        let links = InternalLinks::new();
        let forged = format!("{}{}", InternalLinks::new().prefix, save_href(0));
        assert!(matches!(classify(&links.restore(forged)), LinkAction::Refuse(_)));
    }
}
