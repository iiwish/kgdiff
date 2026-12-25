//! The layout of [kgdiff](https://github.com/iiwish/kgdiff): one stable, deterministic,
//! label-aware set of coordinates for both versions of a knowledge-graph diff (the union
//! layout), so that nothing jumps when a viewer switches between before, after, overlay and
//! replay.
//!
//! [`layout_diff`] places every node of a [`DiffResult`] once, with a force simulation (the
//! parts of d3-force and d3-quadtree it needs are built in) that keeps labels apart, packs
//! disconnected components, and can limit the layout to the changes and their context. The
//! result is deterministic and identical on every target, WebAssembly included: it uses only
//! `+ − × ÷ √`, comparisons and conversions, and a seeded PRNG. [`layout_graph`] lays out one
//! graph, [`layout_diff_on`] and [`layout_after`] carry a previous version's positions through
//! the diff so that the next version stays on the same map, and [`layout_to_json`] and
//! [`layout_from_json`] write and read the `kgdiff.layout` document. [`node_radius`] and
//! [`estimate_label_width`] give the sizes renderers share.
//!
//! # Laying out a diff
//!
//! ```
//! use kgdiff_core::js::json;
//! use kgdiff_core::{DiffOptions, diff};
//! use kgdiff_layout::{GENERATOR, LayoutOptions, layout_diff, layout_from_json, layout_to_json};
//!
//! let before = json::parse(r#"{"nodes":[{"id":"a"},{"id":"b"}],
//!     "edges":[{"source":"a","target":"b","predicate":"p"}]}"#)?;
//! let after = json::parse(r#"{"nodes":[{"id":"a"},{"id":"c"}],
//!     "edges":[{"source":"a","target":"c","predicate":"p"}]}"#)?;
//! let result = diff(&before, &after, &DiffOptions::default())?;
//! let layout = layout_diff(&result, &LayoutOptions::default())?;
//! assert_eq!(layout.positions.len(), 3);
//!
//! // The kgdiff.layout document (version 2), and back.
//! let text = json::to_string(&layout_to_json(&layout));
//! assert!(text.starts_with(r#"{"format":"kgdiff.layout","version":2,"generator":"kgdiff-layout/1""#));
//! let read = layout_from_json(&json::parse(&text)?)?;
//! assert_eq!(read.generator.as_deref(), Some(GENERATOR));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! # Laying out one graph
//!
//! [`layout_graph`] gives one graph the positions [`layout_diff`] gives the diff of that graph
//! with itself, with every node in scope, so that going from a graph to a diff of it moves
//! nothing. A graph laid out with known positions keeps them: the nodes that have one stay
//! exactly where they are, and only the others are placed. Positions are known by id, so this
//! keeps the map of a previous version only for the nodes whose id is the same in both; when ids
//! can change, carry the positions through the diff
//! ([the next section](crate#the-next-version-on-the-same-map)).
//!
//! ```
//! use kgdiff_core::js::json;
//! use kgdiff_core::model::Point;
//! use kgdiff_core::{NormalizeOptions, normalize};
//! use kgdiff_layout::{
//!     LayoutOptions, LayoutStrategy, layout_from_json, layout_graph, layout_to_json,
//! };
//!
//! let first = json::parse(r#"{"nodes":[{"id":"a"},{"id":"b"}],
//!     "edges":[{"source":"a","target":"b","predicate":"p"}]}"#)?;
//! let first = normalize(&first, NormalizeOptions::default())?;
//! let layout = layout_graph(&first, &LayoutOptions::default())?;
//! assert_eq!(layout.stats.strategy, LayoutStrategy::Union);
//!
//! // Stored as a layout document, and read back when the next version arrives.
//! let stored = json::to_string(&layout_to_json(&layout));
//! let previous = layout_from_json(&json::parse(&stored)?)?;
//! assert_eq!(previous.positions, layout.positions);
//!
//! // The next version has a new node, and a and b keep their ids: they do not move, and c is
//! // placed beside them.
//! let next = json::parse(r#"{"nodes":[{"id":"a"},{"id":"b"},{"id":"c"}],
//!     "edges":[{"source":"a","target":"b","predicate":"p"},
//!              {"source":"b","target":"c","predicate":"p"}]}"#)?;
//! let next = normalize(&next, NormalizeOptions::default())?;
//! let mut pinned = LayoutOptions::default();
//! pinned.pinned = previous.positions.clone();
//! let grown = layout_graph(&next, &pinned)?;
//! assert_eq!(grown.stats.strategy, LayoutStrategy::Anchored);
//! assert_eq!(grown.positions["a"], previous.positions["a"]);
//! assert_eq!(grown.positions["b"], previous.positions["b"]);
//! assert!(grown.positions.contains_key("c"));
//!
//! // A layout keeps a known position exactly, but a layout document rounds to 0.01.
//! let mut off_grid = pinned.clone();
//! off_grid.pinned.insert("a".into(), Point { x: 300.125, y: 0.0 });
//! let exact = layout_graph(&next, &off_grid)?;
//! assert_eq!(exact.positions["a"].x, 300.125);
//! let written = layout_from_json(&layout_to_json(&exact))?;
//! assert_eq!(written.positions["a"].x, 300.13);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! A `position` on a node of the graph is a known position as well (a pin wins over it). The
//! positions a layout computes are rounded to 0.01, the grid of the layout document, so the
//! positions read back from a layout document are kept as they are, through any number of
//! versions. A position from elsewhere is kept exactly in the [`LayoutResult`] and rounded when
//! the document is written, so it is not the same number after a round trip.
//!
//! # The next version on the same map
//!
//! A position belongs to a node, not to an id, and the diff is what knows which node of the next
//! version continues which node of the previous one. [`layout_diff_on`] lays the diff out on the
//! previous version's map: every node that map has stays exactly where it is, under whatever id
//! it has now, removed nodes included, and only the new nodes are placed. [`layout_after`] then
//! gives the next version the positions of its diff, without computing any. Going from a
//! version to the next one, and from either to their diff, moves no node.
//!
//! ```
//! use kgdiff_core::js::json;
//! use kgdiff_core::{DiffOptions, NormalizeOptions, diff_graphs, normalize};
//! use kgdiff_layout::{LayoutOptions, layout_after, layout_diff_on, layout_graph};
//!
//! let v1 = json::parse(r#"{"nodes":[{"id":"a"},{"id":"b"},{"id":"c"}],
//!     "edges":[{"source":"a","target":"b","predicate":"p"},
//!              {"source":"b","target":"c","predicate":"p"}]}"#)?;
//! let v1 = normalize(&v1, NormalizeOptions::default())?;
//! let previous = layout_graph(&v1, &LayoutOptions::default())?;
//!
//! // Version 2: b continues under another id, c is gone and d is new.
//! let v2 = json::parse(r#"{"nodes":[{"id":"a"},{"id":"b2","replaces":["b"]},{"id":"d"}],
//!     "edges":[{"source":"a","target":"b2","predicate":"p"},
//!              {"source":"b2","target":"d","predicate":"p"}]}"#)?;
//! let v2 = normalize(&v2, NormalizeOptions::default())?;
//! let diff = diff_graphs(v1, v2, DiffOptions::default())?;
//!
//! // The diff first, on the previous map: b2 is where b was, c stays, and d is placed.
//! let both = layout_diff_on(&diff, &previous, &LayoutOptions::default())?;
//! assert_eq!(both.positions["a"], previous.positions["a"]);
//! assert_eq!(both.positions["b2"], previous.positions["b"]);
//! assert_eq!(both.positions["c"], previous.positions["c"]);
//!
//! // Then version 2, where its diff has it: the layout to store with version 2.
//! let next = layout_after(&diff, &both, &LayoutOptions::default())?;
//! assert_eq!(next.positions.len(), 3);
//! assert_eq!(next.positions["b2"], previous.positions["b"]);
//! assert_eq!(next.positions["d"], both.positions["d"]);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! The order matters. The layout of the next version alone cannot see the nodes that were
//! removed, and may put a new node where one of them was; laid out first, the diff places the
//! new nodes clear of them.
//!
//! # Expanding a changes-only layout
//!
//! [`extend_layout`] adds nodes without moving any node already placed:
//!
//! ```
//! use kgdiff_core::js::json;
//! use kgdiff_core::{DiffOptions, diff};
//! use kgdiff_layout::{LayoutOptions, LayoutScope, extend_layout, layout_diff};
//!
//! let before = json::parse(r#"{"nodes":[{"id":"a"},{"id":"b"},{"id":"c"}],
//!     "edges":[{"source":"a","target":"b","predicate":"p"},
//!              {"source":"b","target":"c","predicate":"p"}]}"#)?;
//! let after = json::parse(r#"{"nodes":[{"id":"a","label":"A"},{"id":"b"},{"id":"c"}],
//!     "edges":[{"source":"a","target":"b","predicate":"p"},
//!              {"source":"b","target":"c","predicate":"p"}]}"#)?;
//! let result = diff(&before, &after, &DiffOptions::default())?;
//! let mut options = LayoutOptions::default();
//! options.scope = Some(LayoutScope::Changes);
//! let focused = layout_diff(&result, &options)?;
//! assert_eq!(focused.hidden["b"], 1); // c is left out
//!
//! let expanded = extend_layout(&result, &focused, &["c".into()], &LayoutOptions::default())?;
//! assert_eq!(expanded.positions["a"], focused.positions["a"]);
//! assert_eq!(expanded.positions["b"], focused.positions["b"]);
//! assert!(expanded.hidden.is_empty());
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

#![warn(missing_docs)]

/// The README's examples, run as tests.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;

mod carry;
mod components;
mod engine;
mod extend;
mod forces;
mod geometry;
mod graph;
mod init;
mod json;
mod math;
mod options;
mod pack;
mod pipeline;
mod prng;
mod quadtree;
mod result;
mod scope;
mod simulate;
#[doc(hidden)]
pub mod table;
mod text_metrics;
mod union;

use kgdiff_core::model::{UnionEdge, UnionId, UnionNode};
use kgdiff_core::{DiffOptions, DiffResult, KGraph, Result, diff_graphs, js::Value};

pub use json::FORMAT;
pub use options::{LayoutOptions, LayoutScope, LayoutStrategy};
pub use result::{LayoutComponent, LayoutResult, LayoutStats, Rect};

/// The engine generation of this crate's layouts, written as `generator` in layout documents
/// (version 2). It changes whenever an algorithm change moves positions for the same input, so
/// that caches can tell layout generations apart (layout documents carry it as `generator`).
pub const GENERATOR: &str = "kgdiff-layout/1";

/// The union graph a layout is computed from: the nodes and edges of a [`DiffResult`] (in any
/// order; they are sorted by id).
#[derive(Clone, Copy, Debug)]
pub struct LayoutInput<'a> {
    /// The union nodes.
    pub nodes: &'a [UnionNode],
    /// The union edges.
    pub edges: &'a [UnionEdge],
}

impl<'a> From<&'a DiffResult> for LayoutInput<'a> {
    fn from(diff: &'a DiffResult) -> LayoutInput<'a> {
        LayoutInput {
            nodes: diff.nodes(),
            edges: diff.edges(),
        }
    }
}

/// A node's radius in world units from its degree: `clamp(4 + 2.2·√degree, 4, 14)`. Shared by
/// every renderer (`nodeRadius` of `@kgdiff/layout`).
pub fn node_radius(degree: f64) -> f64 {
    use math::{max, min};
    min(14.0, max(4.0, 4.0 + 2.2 * max(0.0, degree).sqrt()))
}

/// A deterministic label width estimate without a font engine (`estimateLabelWidth` of
/// `@kgdiff/layout`, which the scene sizes label boxes with).
///
/// The sum of per-character advances × `font_size`: CJK, full-width and emoji 1 em, digits
/// 0.6 em, uppercase letters 0.68 em, spaces 0.3 em, other characters 0.56 em; combining marks,
/// joiners and variation selectors 0 em; a regional-indicator pair (a flag) 1 em. O(length).
pub fn estimate_label_width(text: &str, font_size: f64) -> f64 {
    text_metrics::label_width(text, font_size)
}

/// Computes the shared layout of a diff: deterministic, the same diff and options give the same
/// [`layout_to_json`] bytes on every platform and in WebAssembly.
///
/// Steps: select the scope (`Changes` above `large_graph_threshold` nodes), pick the strategy
/// (`Anchored` when any position is known), lay out every connected component with a seeded
/// force simulation (BFS phyllotaxis start, degree-aware links, many-body, label-aware
/// rectangle collision, weak merge / split springs), pack the components to ~16:10 (isolated
/// nodes in a compact table last), center at the origin (union only) and round to 0.01.
///
/// - The graph laid out has one link per node pair connected in either version (retargeted and
///   carried edges contribute their before form too), so that neither version is favoured.
/// - Scope `Changes` keeps changed nodes, both endpoints of changed edges (either version) and
///   the nodes within `context_hops` of a changed node, never expanding from hubs (degree >
///   `hub_degree`); `hidden` lists the visible nodes with hidden neighbours.
/// - Known positions (`pinned`, then the before node's `position`, then the after node's) are
///   kept exactly (unrounded) in `Anchored` mode; `Union` ignores them. Nothing is centered
///   when anchored, and components without a known node are packed beside the anchored region.
/// - Label boxes: centered below the node (`r + 5` below its center), [`estimate_label_width`]
///   wide (capped at 32 em), one line of 1.25 em, plus the struck old name of renamed nodes.
///   Without `label_aware` only node circles collide, but the bounds still include the labels.
///
/// Ticks per simulation (one per connected component, or the window around new nodes):
/// `clamp(300 − 25·log₂(N), 120, 300)` up to 2000 nodes, then `max(30, 120 · 2000 / N)`
/// (`iterations` overrides both; `stats.iterations` reports the largest simulation's).
/// O(I · N log N) for I ticks (Barnes–Hut charge, quadtree collision).
///
/// # Errors
///
/// `invalid-input` for invalid options (negative distances, a non-finite pin, …).
pub fn layout_diff<'a>(
    input: impl Into<LayoutInput<'a>>,
    options: &LayoutOptions,
) -> Result<LayoutResult> {
    pipeline::layout(&table::LayoutTable::from(input.into()), options)
}

/// The layout of one graph: the positions [`layout_diff`] gives the diff of `graph` with itself,
/// with every node in scope. Positions and radii are keyed by node id.
///
/// That is the definition, and what a viewer relies on when it goes from a graph to a diff of it
/// without moving a node: for every graph `g` and options `o`,
/// `layout_to_json(&layout_graph(&g, &o)?)` is byte for byte
/// `layout_to_json(&layout_diff(&diff_graphs(g.clone(), g.clone(), d)?, &o_all)?)`, where `d` is
/// [`DiffOptions::default`] with `g`'s edge identity and `o_all` is `o` with scope
/// [`LayoutScope::All`].
///
/// - The scope is always `All`, whatever the size of the graph: `large_graph_threshold`,
///   `context_hops` and `hub_degree` have no effect on the result (a value [`layout_diff`]
///   rejects is still rejected).
/// - Known positions work as in [`layout_diff`]: a pin in `options.pinned`, or a `position` on a
///   node of the graph, makes the layout `Anchored`. Those nodes stay exactly where they are and
///   only the others are placed. Positions are known by id: the previous version's positions
///   keep its map for the nodes whose id is the same in both versions, and no others. When ids
///   can change (a `replaces` hint, a match by similarity, an id given to another node), lay
///   out the diff with [`layout_diff_on`] and take the next version from it with
///   [`layout_after`] (see the [crate documentation](crate#the-next-version-on-the-same-map)).
///
/// The graph is diffed with itself to build the union, which costs about 30 ms for 10k nodes and
/// 30k edges.
///
/// New in 0.9 (RFC 0003, part 1).
///
/// # Errors
///
/// `invalid-input` for scope `Changes` (one graph has no changes to select) and for the options
/// [`layout_diff`] rejects.
pub fn layout_graph(graph: &KGraph, options: &LayoutOptions) -> Result<LayoutResult> {
    of_the_identical_diff(graph, &options.for_graph()?)
}

/// The layout of the diff of `graph` with itself.
fn of_the_identical_diff(graph: &KGraph, options: &LayoutOptions) -> Result<LayoutResult> {
    let mut diff_options = DiffOptions::default();
    diff_options.edge_identity = graph.edge_identity();
    let identical = diff_graphs(graph.clone(), graph.clone(), diff_options)?;
    pipeline::layout(
        &table::LayoutTable::from(LayoutInput::from(&identical)),
        options,
    )
}

/// The layout of a diff on the map of its before version: every node `previous` places stays
/// exactly where it is, and only the other nodes are placed.
///
/// `previous` is a layout of the before version: of [`layout_graph`] or [`layout_after`], or
/// one read back from a layout document. Its positions are carried through the diff, not by id:
/// a union node with a `before_id` takes the position `previous` has for that id, under whatever
/// union id it has. So, bit for bit:
///
/// - a node that continues stays where it was, also under another id (a `replaces` hint, a
///   match by similarity);
/// - a removed node stays where it was, also when its id now names another node and its union
///   id ends in `@before`;
/// - a new node is placed, also when it took over an id of the before version; it is placed
///   clear of the removed nodes, which the layout of the after version alone could not see.
///
/// It is [`layout_diff`] with those positions as pins and every node in scope:
///
/// - A pin in `options.pinned` (keyed by union id) wins over `previous`, and `previous` wins
///   over a `position` on a node of either graph, which is still read for a node `previous`
///   does not place.
/// - A node without a known position is placed. `previous` need not cover the before version;
///   when nothing is known at all, the result is the `Union` layout of the diff.
/// - The scope is always `All`, whatever the size of the diff, as in [`layout_graph`].
/// - Kept positions are not rounded. Those of a layout this crate computed, or of a layout
///   document, are on the document's 0.01 grid already, and stay as written through any number
///   of versions.
///
/// [`layout_after`] then gives the after version its layout from this one. In that order a
/// version, the next one and their diff share one map; [`layout_graph`] with
/// `options.pinned = previous.positions.clone()` gives that only when no id changes.
///
/// New in 0.9 (RFC 0003, part 1).
///
/// # Errors
///
/// `invalid-input` for scope `Changes` (the map has every node), for strategy `Union` (it would
/// ignore `previous`) and for the options [`layout_diff`] rejects.
pub fn layout_diff_on<'a>(
    input: impl Into<LayoutInput<'a>>,
    previous: &LayoutResult,
    options: &LayoutOptions,
) -> Result<LayoutResult> {
    carry::diff_on(&table::LayoutTable::from(input.into()), previous, options)
}

/// The layout of the after version of a diff on the map of the diff: every node is where
/// `layout` has it, and nothing is computed.
///
/// `layout` is a layout of `diff` that places every node of the after version, such as the
/// result of [`layout_diff_on`]. The result is keyed by the ids of the after version: a position
/// is read from `layout` by union id and written under the node's `after_id`, bit for bit. The
/// positions of removed nodes are not read.
///
/// It is [`layout_graph`] of `diff.after` with those positions as pins, so everything but the
/// positions is what the after version has on its own: the radii are of its own degrees (the
/// diff's are the larger of both versions'), and the bounds and components are its own. It can
/// be stored with the version and be `previous` for the version after it.
///
/// - `options` are those `layout` was computed with; of them only `font_size` shows in the
///   result (the bounds include the labels). `options.pinned` is not read.
/// - `stats.iterations` is 0, and `stats.strategy` is `Anchored` unless the after version is
///   empty.
///
/// New in 0.9 (RFC 0003, part 1).
///
/// # Errors
///
/// `invalid-input` when `layout` has no position for a node of the after version (a layout of
/// scope `Changes`, or of another diff; details: `node`, the union id), for scope `Changes`,
/// for strategy `Union` and for the options [`layout_diff`] rejects.
pub fn layout_after(
    diff: &DiffResult,
    layout: &LayoutResult,
    options: &LayoutOptions,
) -> Result<LayoutResult> {
    options.keeps_positions("the positions of the diff's layout are kept")?;
    let mut options = options.for_graph()?;
    options.pinned = carry::after_pins(&table::LayoutTable::from(LayoutInput::from(diff)), layout)?;
    of_the_identical_diff(&diff.after, &options)
}

/// Adds `nodes` (currently outside the layout) next to their placed neighbours without moving
/// any node already placed: what a viewer does when a collapsed group of a changes-only layout is
/// expanded.
///
/// Ids already placed are ignored (the layout comes back unchanged when nothing is new). New
/// nodes without a path to a placed node are laid out on their own and packed beside the existing
/// bounds. `hidden` is recounted for scope `Changes`; `stats.strategy` and `stats.iterations` are
/// kept from `layout`.
///
/// # Errors
///
/// `invalid-input` when an id is not a node of the diff, or for invalid options.
pub fn extend_layout<'a>(
    input: impl Into<LayoutInput<'a>>,
    layout: &LayoutResult,
    nodes: &[UnionId],
    options: &LayoutOptions,
) -> Result<LayoutResult> {
    extend::extend(
        &table::LayoutTable::from(input.into()),
        layout,
        nodes,
        options,
    )
}

/// The `kgdiff.layout` document of a layout: version 2 with its `generator` (version 1 for a
/// version 1 document read back), keys sorted by id, coordinates and radii rounded to 0.01.
/// Write it with [`kgdiff_core::js::json::to_string`];
/// `layout_to_json(&layout_from_json(&document)?)` reproduces the document.
pub fn layout_to_json(layout: &LayoutResult) -> Value {
    json::to_json(layout)
}

/// Reads a `kgdiff.layout` document of version 1 or 2.
///
/// # Errors
///
/// `invalid-input` for a malformed document, `unsupported-version` for another version.
pub fn layout_from_json(document: &Value) -> Result<LayoutResult> {
    json::from_json(document)
}
