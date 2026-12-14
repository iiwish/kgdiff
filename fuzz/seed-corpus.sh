#!/usr/bin/env bash
# Fills fuzz/corpus/<target>/ with small files from conformance/ and examples/datasets/. Run from
# anywhere; re-running adds only what is missing. The corpus is not committed (fuzz/.gitignore):
# the seeds are these files, and libFuzzer grows the rest.
set -euo pipefail
cd "$(dirname "$0")/.."
max=16384 # bytes: small seeds mutate faster
out=fuzz/corpus

put() { # put <target> <source file> <prefix byte as octal, or empty>
  local dir="$out/$1" name
  mkdir -p "$dir"
  name=$(printf '%s' "$2" | tr '/' '_')
  if [ -n "${3:-}" ]; then
    { printf "\\$3"; cat "$2"; } >"$dir/$name"
  else
    cp "$2" "$dir/$name"
  fi
}

selector() { # the parse_graph / detect_format selector byte for a file name
  case "$1" in
    *.jsonld) echo 001 ;; *.json) echo 000 ;; *.ttl) echo 002 ;; *.nt) echo 003 ;;
    *.nq) echo 004 ;; *.trig) echo 005 ;; *.owl | *.rdf) echo 006 ;; *.obo) echo 007 ;;
    *.graphml) echo 010 ;; *.gexf) echo 011 ;; *) echo 012 ;;
  esac
}

while IFS= read -r f; do
  base=$(basename "$f")
  case "$base" in
    *.ttl | *.nt | *.nq | *.trig | *.owl | *.rdf | *.obo | *.jsonld | *.graphml | *.gexf)
      put parse_graph "$f" "$(selector "$base")"
      put parse_graph "$f" 012 # auto-detection
      put detect_format "$f" 000
      ;;
    delta.json | delta.inverse.json) put delta "$f" "" ;;
    diff.json) put diff_from_json "$f" ""; put unpack_diff_json "$f" "" ;;
    diff.packed.json) put unpack_diff_json "$f" ""; put diff_from_json "$f" "" ;;
    before.json | after.json | graph.before.json | graph.after.json)
      put parse_graph "$f" 000
      put json_parse "$f" ""
      ;;
    *.json) put json_parse "$f" "" ;;
  esac
done < <(find conformance examples/datasets -type f -size -"${max}"c | LC_ALL=C sort)

# Before/after pairs for the diff target, joined with a NUL.
for before in $(find conformance/cases -name before.json -size -"${max}"c | LC_ALL=C sort); do
  after="$(dirname "$before")/after.json"
  [ -f "$after" ] || continue
  mkdir -p "$out/diff"
  { cat "$before"; printf '\0'; cat "$after"; } >"$out/diff/$(printf '%s' "$before" | tr '/' '_')"
done
# Sessions for mcp_session: what a client writes on stdin, one message per line. The files they
# name (a.json, b.json, a.ttl, b.nt, a.obo, b.obo) are the ones the target puts in memory.
session() { # session <name> <line>…
  local name=$1
  shift
  mkdir -p "$out/mcp_session"
  printf '%s\n' "$@" >"$out/mcp_session/$name"
}
init='{"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"seed","version":"1"}}}'
initialized='{"jsonrpc":"2.0","method":"notifications/initialized"}'
meta='"_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":{}}'
session legacy-handshake "$init" "$initialized" \
  '{"jsonrpc":"2.0","id":1,"method":"ping"}' \
  '{"jsonrpc":"2.0","id":2,"method":"tools/list"}'
session legacy-diff-json "$init" "$initialized" \
  '{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"diff_graphs","arguments":{"before":"a.json","after":"b.json","match":"auto","threshold":0.8,"hierarchy":["subClassOf"],"ignore_attrs":["updated"],"hunk_limit":2}}}'
session legacy-report-rdf "$init" "$initialized" \
  '{"jsonrpc":"2.0","id":"r","method":"tools/call","params":{"name":"write_report","arguments":{"before":"a.ttl","after":"b.nt","output":"out/report.html","title":"Review"}}}'
session modern-discover-list \
  "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"server/discover\",\"params\":{$meta}}" \
  "{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/list\",\"params\":{$meta}}"
session modern-tools \
  "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"tools/call\",\"params\":{$meta,\"name\":\"diff_graphs\",\"arguments\":{\"before\":\"a.obo\",\"after\":\"b.obo\",\"format\":\"obo\"}}}" \
  "{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/call\",\"params\":{$meta,\"name\":\"write_report\",\"arguments\":{\"before\":\"a.json\",\"after\":\"b.json\",\"output\":\"report.html\"}}}"
session list-and-text "$init" "$initialized" \
  '{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"list_changes","arguments":{"before":"a.json","after":"b.json","offset":1,"limit":2}}}' \
  '{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"diff_graphs","arguments":{"before":"a.ttl","after_text":"<http://e/a> <http://e/b> <http://e/c> .","after_format":"ntriples"}}}' \
  '{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"write_report","arguments":{"before_text":"{\"nodes\":[{\"id\":\"x\"}],\"edges\":[]}","after":"b.json","format":"json","output":"before_text"}}}' \
  '{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"list_changes","arguments":{"before_text":"","after_text":"x","limit":0}}}' \
  '{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"list_changes","arguments":{"before":"a.json","after":"b.json","kind":"relations","phase":"restructure","node":"b","limit":1}}}'
session errors "$init" \
  '{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"write_report","arguments":{"before":"a.json","after":"b.json","output":"a.json"}}}' \
  '{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"diff_graphs","arguments":{"before":"missing.json","after":"-","extra":1}}}' \
  '{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"nope"}}' \
  '{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"_meta":{"io.modelcontextprotocol/protocolVersion":"2099-01-01"}}}' \
  '{"jsonrpc":"2.0","id":null,"method":"ping"}' \
  '[{"jsonrpc":"2.0","id":5,"method":"ping"}]' \
  '{"jsonrpc":"2.0","id":6,"result":{}}' \
  'not json'

find "$out" -type f | wc -l | xargs echo "seeds:"
