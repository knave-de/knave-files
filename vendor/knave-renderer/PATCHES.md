# Local knave-renderer changes

Based on the MIT-licensed knave-renderer 0.0.2 crate. `src/text.rs` matches knave-ui PR #37 (https://github.com/knave-de/knave-ui/pull/37, commit `60b215b`). Remove this copy and the `[patch.crates-io]` entry once a release includes that work.

The text layout cache is sized from `MAX_ELEMENTS` with a 32 MiB ceiling, instead of 128 entries. Eviction drops the least recently used quarter in one pass. Before this change, every relayout of a large folder reshaped all of its text.

The local copy omits the crate's Cargo.lock and Cargo.toml.orig.
