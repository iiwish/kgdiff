//! RFC 0004: direction survives every reader and participates in the graph hash.
use kgdiff_core::js::Value;
use kgdiff_core::{hash_graph, normalize};
use kgdiff_formats::{ParseResult, ParseWarningCode, parse_graph};

fn read(input: &str) -> ParseResult {
    parse_graph(input, &Default::default()).unwrap()
}

fn hash(input: &str) -> String {
    let g = normalize(&Value::Object(read(input).graph), Default::default()).unwrap();
    hash_graph(&g).to_owned()
}

fn edge(input: &str) -> Value {
    read(input).graph.get("edges").unwrap().as_array().unwrap()[0].clone()
}

#[test]
fn reversed_undirected_edges_agree_across_dialects() {
    let json = r#"{"directed":false,"nodes":[{"id":"a"},{"id":"b"}],"links":[{"source":"a","target":"b"}]}"#;
    let expected = hash(json);
    for text in [
        r#"<graphml><graph edgedefault="directed"><node id="a"/><node id="b"/><edge source="b" target="a" directed="false"/></graph></graphml>"#,
        r#"<gexf><graph defaultedgetype="undirected"><nodes><node id="a"/><node id="b"/></nodes><edges><edge source="b" target="a"/></edges></graph></gexf>"#,
        r#"{"directed":false,"nodes":[{"id":"a"},{"id":"b"}],"links":[{"source":1,"target":0}]}"#,
        r#"{"directed":false,"nodes":[{"id":"a"},{"id":"b"}],"edges":[{"source":"b","target":"a"}]}"#,
        r#"{"options":{"type":"undirected"},"nodes":[{"key":"a"},{"key":"b"}],"edges":[{"source":"b","target":"a"}]}"#,
        r#"{"options":{"type":"mixed"},"nodes":[{"key":"a"},{"key":"b"}],"edges":[{"source":"b","target":"a","undirected":true}]}"#,
    ] {
        assert_eq!(hash(text), expected, "{text}");
        assert!(read(text).warnings.is_empty());
    }
    assert_ne!(hash(&json.replace("false", "true")), expected);
}

#[test]
fn mutual_keeps_written_ends_and_edge_type_overrides_the_default() {
    let xml = r#"<gexf><graph defaultedgetype="mutual"><edges><edge source="b" target="a"/></edges></graph></gexf>"#;
    let explicit = xml
        .replace("mutual", "directed")
        .replace("<edge ", r#"<edge type="mutual" "#);
    assert_eq!(hash(xml), hash(&explicit));
    let e = edge(xml);
    assert_eq!(e.get("source").and_then(Value::as_str), Some("b"));
    assert_eq!(
        e.get("attrs").unwrap().get("mutual"),
        Some(&Value::Bool(true))
    );
    let directed = xml.replace("<edge ", r#"<edge type="directed" "#);
    assert_ne!(hash(xml), hash(&directed));
    assert!(edge(&directed).get("attrs").is_none());
}

#[test]
fn conflicting_fields_warn_and_marked_documents_are_not_reinterpreted() {
    for text in [
        r#"<graphml><key id="u" for="edge" attr.name="undirected" attr.type="boolean"/><graph edgedefault="undirected"><edge source="b" target="a"><data key="u">false</data></edge></graph></graphml>"#,
        r#"{"directed":false,"nodes":[],"edges":[{"source":"b","target":"a","attrs":{"undirected":false}}]}"#,
    ] {
        assert_eq!(
            read(text).warnings[0].code,
            ParseWarningCode::EdgeDirectionConflict
        );
        assert_eq!(
            edge(text).get("attrs").unwrap().get("undirected"),
            Some(&Value::Bool(true))
        );
    }
    let override_edge = r#"{"options":{"type":"undirected"},"nodes":[{"key":"a"},{"key":"b"}],"edges":[{"source":"b","target":"a","undirected":false,"attributes":{"undirected":true}}]}"#;
    assert!(edge(override_edge).get("attrs").is_none());
    assert_eq!(
        edge(override_edge).get("source").and_then(Value::as_str),
        Some("b")
    );
    assert_eq!(
        read(override_edge).warnings[0].code,
        ParseWarningCode::EdgeDirectionConflict
    );
    let marked = r#"{"format":"kgdiff.graph","version":1,"directed":false,"multigraph":true,"nodes":[],"edges":[{"source":"b","target":"a","key":3,"attrs":{"undirected":false}}]}"#;
    assert_eq!(
        edge(marked).get("source").and_then(Value::as_str),
        Some("b")
    );
    assert_eq!(
        edge(marked).get("attrs").unwrap().get("undirected"),
        Some(&Value::Bool(false))
    );
    assert!(read(marked).warnings.is_empty());
    for field in ["edges", "links"] {
        let multi = format!(
            r#"{{"multigraph":true,"nodes":[],"{field}":[{{"source":"b","target":"a","key":3}}]}}"#
        );
        assert!(edge(&multi).get("attrs").is_none());
        assert!(read(&multi).warnings[0].message.contains("key"));
    }
}

#[test]
fn multigraph_only_warns_for_unused_non_null_keys() {
    let mut options = kgdiff_formats::ParseOptions::default();
    options.json.predicate = Some("key".into());
    for field in ["links", "edges"] {
        let text = format!(
            r#"{{"multigraph":true,"nodes":[],"{field}":[{{"source":"a","target":"b","key":"rel"}}]}}"#
        );
        let parsed = parse_graph(&text, &options).unwrap();
        assert!(parsed.warnings.is_empty());
        let mapped = &parsed.graph.get("edges").unwrap().as_array().unwrap()[0];
        assert_eq!(mapped.get("predicate").and_then(Value::as_str), Some("rel"));
        assert!(mapped.get("attrs").is_none());

        let null = text.replace(r#""rel""#, "null");
        assert!(read(&null).warnings.is_empty());
        assert_eq!(
            edge(&null).get("attrs").unwrap().get("key"),
            Some(&Value::Null)
        );
    }
}

#[test]
fn invalid_graphology_direction_warns_and_uses_the_graph_default() {
    let graph = r#"{"options":{"type":"undirected"},"nodes":[{"key":"a"},{"key":"b"}],"edges":[{"source":"b","target":"a","undirected":null}]}"#;
    assert!(read(graph).warnings.is_empty());
    for value in [r#""yes""#, "1"] {
        let text = graph.replace("null", value);
        let parsed = read(&text);
        assert_eq!(parsed.warnings.len(), 1);
        assert_eq!(
            parsed.warnings[0].code,
            ParseWarningCode::EdgeDirectionConflict
        );
        assert_eq!(edge(&text), edge(graph));
        assert_eq!(edge(&text).get("source").and_then(Value::as_str), Some("a"));
    }
}
