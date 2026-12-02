# blitz-dom 0.3.0-beta.2, patched for esMail

A copy of [blitz-dom](https://github.com/DioxusLabs/blitz) 0.3.0-beta.2 as
published on crates.io (MIT OR Apache-2.0), used through `[patch.crates-io]`
in the workspace `Cargo.toml`. Each change is marked with an `esMail patch:`
comment. Drop this copy once upstream carries them.

- `src/layout/table.rs`: in the automatic table layout a percentage column
  width (`<td width="50%">`, `width: 50%`) becomes `minmax(min-content, 50%)`
  instead of `auto`, so mail layouts keep their columns even when one is
  empty or holds only a blocked image.
- `src/layout/mod.rs`: a table in the automatic layout is laid out at least
  as wide as its min-content width, whatever its `width` says (CSS 2.1
  17.5.2), so a `<table width="600" align="center">` holding a 640-wide table
  is centred at its real width instead of running off the right edge. A
  `table-layout: fixed` table keeps its width.
- `src/layout/table.rs`: a block, flex or grid box directly in a table row
  (`td { display: block }`, which mobile mail styles use to stack columns) is
  laid out as a cell instead of being dropped. Consecutive ones (whitespace
  between them aside) stack, each in an inserted grid row that the row's
  other cells, rowspans included, also span. Inline-level ones
  (`display: inline-block`) are cells side by side, without wrapping.
- `src/util.rs`: SVG `<image href>` is resolved only for `data:` URLs.
  usvg's default reads any other href as a file path, so a mail's SVG could
  read local files or reach a UNC share (leaking Windows credentials).
