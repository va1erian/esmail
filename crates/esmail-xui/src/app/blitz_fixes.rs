//! Stop-gaps for Blitz rendering defects that real mail hits, applied to
//! every page the reading pane shows. Shared with the `blitz_view` example
//! (`#[path]`), so it renders what the pane does.

/// Blitz 0.3.0-beta.2 paints the cells of a `border-collapse: collapse` table
/// with a `medium` border in `currentColor` even when their `border-style` is
/// `none`: nearly every marketing mail collapses its layout tables, which then
/// show thick black frames. Only tables meant to be borderless (no `border`
/// attribute, or `border="0"`) and their own cells get a zero width; `:where`
/// keeps the specificity at zero, so any border the message sets itself still
/// wins. Prepend it to the page; remove it once Blitz resolves collapsed
/// borders by style.
pub const COLLAPSED_BORDER_FIX: &str = "<style>\
    :where(table:not([border]), table[border=\"0\"]),\
    :where(table:not([border]), table[border=\"0\"]) > :where(thead, tbody, tfoot) > tr > :where(td, th)\
    { border-width: 0 }</style>";
