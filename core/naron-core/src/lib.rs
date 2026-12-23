//! Naron's shared core. Pure Rust with no platform dependencies so the same code runs:
//! - in the web UI / Android WebView today, through `naron-core-wasm` (wasm-bindgen),
//! - natively on Android later, through a UniFFI crate (Kotlin/Compose screens),
//! - in Meissa (the terminal app, `~/Projects/acrux/meissa`) as a plain path dependency.
//!
//! Modules:
//! - [`diff`]: changed-line counts between two texts (Myers LCS on the trimmed middle).
//! - [`files`]: the "files touched" list of one chat message (tool-call inputs/outputs + links).
//! - [`color`]: CSS colour parsing and sRGB <-> OKLab/OKLCH.
//! - [`decor`]: decoration tiles (edges, ribbons, blobs) animated by GPU transforms.
//! - [`fx`]: the effects engine: spring-driven palette transitions (retargetable, no cooldown)
//!   and the nebula backdrop renderer.

pub mod color;
pub mod decor;
pub mod diff;
pub mod files;
pub mod fx;
pub mod git_graph;
pub mod title;
