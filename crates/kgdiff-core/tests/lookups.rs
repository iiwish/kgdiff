//! Read-only lookups on a diff before and after its indexes are built.

use kgdiff_core::js::{Value, json};
use kgdiff_core::{DiffOptions, DiffResult, diff};

const BEFORE: &str = r#"{"nodes":[{"id":"animal","label":"Animal"},{"id":"bird","label":"Bird"},{"id":"cat","label":"Cat","attrs":{"legs":4}},{"id":"dog","label":"Dog"},{"id":"dodo","label":"Dodo"}],"edges":[{"source":"bird","target":"animal","predicate":"is_a"},{"source":"cat","target":"animal","predicate":"is_a"},{"source":"dog","target":"animal","predicate":"is_a"},{"source":"dodo","target":"bird","predicate":"eats"}]}"#;
const AFTER: &str = r#"{"nodes":[{"id":"animal","label":"Animal"},{"id":"bird","label":"Bird"},{"id":"cat","label":"House cat","attrs":{"legs":4}},{"id":"dog","label":"Dog"},{"id":"owl","label":"Owl"}],"edges":[{"source":"bird","target":"animal","predicate":"is_a"},{"source":"cat","target":"animal","predicate":"is_a"},{"source":"dog","target":"animal","predicate":"is_a"},{"source":"owl","target":"bird","predicate":"is_a"}]}"#;

fn zoo() -> DiffResult {
    let graph = |text: &str| -> Value { json::parse(text).unwrap() };
    diff(&graph(BEFORE), &graph(AFTER), &DiffOptions::default()).unwrap()
}

/// Looks every element up once, which builds every table.
fn look_everything_up(d: &DiffResult) {
    for n in d.nodes() {
        assert_eq!(d.node(&n.id).map(|m| &m.id), Some(&n.id));
        if let Some(id) = &n.before_id {
            assert_eq!(d.node_by_before(id).map(|m| &m.id), Some(&n.id));
        }
        if let Some(id) = &n.after_id {
            assert_eq!(d.node_by_after(id).map(|m| &m.id), Some(&n.id));
        }
    }
    for e in d.edges() {
        assert_eq!(d.edge(&e.id).map(|f| &f.id), Some(&e.id));
    }
    for h in d.hunks() {
        assert_eq!(d.hunk(&h.id).map(|g| &g.id), Some(&h.id));
    }
    assert_eq!(d.edges_of("animal").count(), 3);
}

#[test]
fn finds_every_element_on_repeated_lookups() {
    let d = zoo();
    look_everything_up(&d);
    look_everything_up(&d);
    assert!(d.node("missing").is_none() && d.edge("missing").is_none());
    assert!(d.node_by_before("owl").is_none());
    assert!(d.node_by_after("dodo").is_none());
    assert!(d.hunk("missing").is_none());
    assert_eq!(d.edges_of("missing").count(), 0);
    let incident: Vec<&str> = d.edges_of("bird").map(|e| e.id.as_str()).collect();
    let mut sorted = incident.clone();
    sorted.sort();
    assert_eq!(incident, sorted);
    assert_eq!(incident.len(), 3);
    assert_eq!(d.edges_of("animal").count(), 3);
}
