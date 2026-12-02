//! `blitz-view-d2d` — a prototype HTML view that lays a page out and
//! rasterises it with [Blitz](https://github.com/DioxusLabs/blitz) (Stylo,
//! Taffy, Parley, `vello_cpu`) and shows it through
//! [win32ui](https://github.com/va1erian/win32ui), as an alternative to
//! `litehtml-view-d2d` with the same API.
//!
//! # Design
//!
//! An **engine thread** owns the Blitz document (`!Send`). It lays the page
//! out at the view's real size and draws it in **tiles**: bands the view's
//! width and [`TILE_HEIGHT`](crate::engine) device pixels tall, each a CPU
//! raster sent to the UI thread as RGBA.
//!
//! The **widget** uploads tiles as Direct2D bitmaps and scrolls by drawing
//! them at an offset, snapped to whole device pixels so they are never
//! resampled. Scrolling never waits for the engine: the widget asks for the
//! visible tiles first, then outwards (below before above) as far as a byte
//! budget allows, and the engine re-reads the request between tiles. A new
//! layout (resize, a late resource) leaves the old tiles on screen until
//! their replacements arrive.
//!
//! Links are geometry: each layout comes with every `<a href>`'s boxes, so
//! clicks and the hand cursor are answered on the UI thread.
//!
//! Selection runs on the engine through Blitz's own selection, which paints
//! the highlight; each layout carries the selected text for copying.
//!
//! `data:` URLs (esMail's inline parts) are answered from the URL. Remote
//! images load only through the host's [`ImageFetcher`]; nothing else remote
//! or local is ever read. `:hover` styles are not implemented.
//!
//! # On other targets
//!
//! This crate compiles to an empty crate on non-Windows.

#![cfg(windows)]
#![warn(missing_docs)]

mod engine;
mod fixes;
mod fonts;
mod links;
mod net;
mod raster;
mod selection;
#[cfg(test)]
mod table_tests;
mod view;
mod widget;

pub use crate::net::ImageFetcher;
pub use crate::view::{BlitzHtmlView, BlitzHtmlViewEvent};
pub use crate::widget::TileStats;
