# Local knave-ui changes

Based on the MIT-licensed knave-ui 0.0.2 crate. `src/` and `tests/` match knave-ui PR #38 (https://github.com/knave-de/knave-ui/pull/38, commit `5850342`). Remove this copy and the `[patch.crates-io]` entry once a release includes that work.

- Input events no longer clear the whole computed-style cache. Only nodes whose interaction or pseudo-class state changed, and their descendants, are restyled.
- Computed styles carry their in-scope custom properties, so resolving `var()` no longer rematches every rule against every ancestor.
- Ellipsized labels are cached per node instead of being reshaped on every paint.
- The drop-target outline color is resolved only for the drop target.
- Drag sources can carry a preview image shown in the drag ghost, and an active ghost's label can be updated (knave-ui branch `feat/drag-preview`, commit `9154287`, PR #39).
- Hover is re-resolved after layout, so highlights and tooltips follow content that scrolls under a still pointer.
- Tooltips are sized to their text instead of always 280px wide (knave-ui PR #40, https://github.com/knave-de/knave-ui/pull/40, commit `9903020`).
- Menus fit their widest row, grow to the window height before scrolling, left-align labels and draw a tab-separated shortcut hint right-aligned and muted (knave-ui PR #41, https://github.com/knave-de/knave-ui/pull/41, commit `d63ab42`).

The local copy omits the crate's Cargo.lock and Cargo.toml.orig.
