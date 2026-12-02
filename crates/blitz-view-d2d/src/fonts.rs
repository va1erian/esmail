//! The fonts a page draws with: the system's, with symbol coverage added.

use std::sync::Arc;

use blitz_dom::FontContext;
use fontique::{Blob, Collection, CollectionOptions, FallbackKey, Script, SourceCache};

/// Covers arrows, dingbats and other symbols mail decorates buttons with.
const SYMBOL_FAMILY: &str = "Segoe UI Symbol";

/// The font context Blitz would build for itself, except that symbols a
/// page's fonts lack fall back to [`SYMBOL_FAMILY`].
///
/// Fontique picks one system fallback font per script, from a sample of that
/// script's letters, so a `➔` in Latin text falls back to a Latin font that
/// does not have it and draws as a box. The symbol font goes after the
/// fallback for Latin and script-neutral text, not in the generic families,
/// where it would win over the colour emoji font.
pub(crate) fn context() -> FontContext {
    let mut collection = Collection::new(CollectionOptions {
        shared: false,
        system_fonts: true,
    });
    collection.register_fonts(Blob::new(Arc::new(blitz_dom::BULLET_FONT) as _), None);
    if let Some(symbols) = collection.family_id(SYMBOL_FAMILY) {
        for script in [Script::from_bytes(*b"Latn"), Script::from_bytes(*b"Zyyy")] {
            let key = FallbackKey::new(script, None);
            let mut families: Vec<_> = collection.fallback_families(key).collect();
            families.push(symbols);
            collection.set_fallbacks(key, families.into_iter());
        }
    }
    FontContext {
        collection,
        source_cache: SourceCache::new_shared(),
    }
}
