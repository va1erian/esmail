//! The engine behind the reading pane, chosen at build time: `view-lazywebview`
//! (the default) or `view-blitz` (kept for A/B comparison). Both backends offer
//! the same [`BodyView`], so the reader does not know which one it drives; an
//! `esmail-win32` built without `view-blitz` neither compiles nor links Blitz
//! (a workspace build still compiles the `blitz-view-d2d` member itself).

#[cfg(all(feature = "view-lazywebview", feature = "view-blitz"))]
compile_error!("enable exactly one of the features `view-lazywebview` and `view-blitz`");
#[cfg(not(any(feature = "view-lazywebview", feature = "view-blitz")))]
compile_error!("enable one of the features `view-lazywebview` (the default) and `view-blitz`");

#[cfg(feature = "view-blitz")]
mod blitz;
#[cfg(feature = "view-lazywebview")]
mod lazywebview;

#[cfg(feature = "view-blitz")]
pub use blitz::BodyView;
#[cfg(feature = "view-blitz")]
pub use blitz_view_d2d::ImageFetcher;
#[cfg(feature = "view-lazywebview")]
pub use lazywebview::BodyView;
#[cfg(feature = "view-lazywebview")]
pub use win32ui_webview::ImageFetcher;
