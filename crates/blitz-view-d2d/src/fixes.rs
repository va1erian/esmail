//! Stop-gaps for Blitz rendering defects that real mail hits, added to every
//! page as user-agent style (so they never change the page's parsing mode,
//! as markup put ahead of its `<!doctype>` would).

/// Blitz 0.3.0-beta.2 paints the cells of a `border-collapse: collapse` table
/// with a `medium` border in `currentColor` even when their `border-style` is
/// `none`: nearly every marketing mail collapses its layout tables, which then
/// show thick black frames. Only tables meant to be borderless (no `border`
/// attribute, or `border="0"`) and their own cells get a zero width, so any
/// border the message sets itself still wins. Remove once Blitz resolves
/// collapsed borders by style.
pub(crate) const COLLAPSED_BORDERS: &str = "\
    :where(table:not([border]), table[border=\"0\"]),\
    :where(table:not([border]), table[border=\"0\"]) > :where(thead, tbody, tfoot) > tr > :where(td, th)\
    { border-width: 0 }";
