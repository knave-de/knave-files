# Local knave-ui changes

Based on the MIT-licensed knave-ui 0.0.2 crate. `src/` and `tests/` match knave-ui PR #38 (https://github.com/knave-de/knave-ui/pull/38, commit `69d5064`). Remove this copy and the `[patch.crates-io]` entry once a release includes that work.

- Input events no longer clear the whole computed-style cache. Only nodes whose interaction or pseudo-class state changed, and their descendants, are restyled.
- Computed styles carry their in-scope custom properties, so resolving `var()` no longer rematches every rule against every ancestor.
- Ellipsized labels are cached per node instead of being reshaped on every paint.
- The drop-target outline color is resolved only for the drop target.
- Drag sources can carry a preview image shown in the drag ghost, and an active ghost's label can be updated (knave-ui branch `feat/drag-preview`, commit `e5ef40a`).
- Hover is re-resolved after layout, so highlights and tooltips follow content that scrolls under a still pointer.

The local copy omits the crate's Cargo.lock and Cargo.toml.orig.
