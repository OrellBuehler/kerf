#!/bin/sh
# A stand-in for a model, to try the runner without one: the same MCP calls every time.
# It plays the interview-to-45s solution (seconds 14 to 60 of the first asset), then writes the
# stats file the runner reads. Run it as: kerf-evals run interview-to-45s --agent 'sh "$KERF_EVAL_EVALS/stub-agent.sh"'
set -eu
hdr=$(mktemp)
trap 'rm -f "$hdr"' EXIT
sid=""

call() {
  set -- -sS --max-time 60 -D "$hdr" \
    -H "Authorization: Bearer $KERF_EVAL_TOKEN" \
    -H 'Content-Type: application/json' \
    -H 'Accept: application/json, text/event-stream' \
    -d "$1"
  [ -z "$sid" ] || set -- "$@" -H "Mcp-Session-Id: $sid"
  curl "$@" "$KERF_EVAL_URL"
}

call '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26","capabilities":{},"clientInfo":{"name":"stub-agent","version":"0"}}}' >/dev/null
sid=$(sed -n 's/^[Mm]cp-[Ss]ession-[Ii]d: *//p' "$hdr" | head -1 | tr -d '\r')
call '{"jsonrpc":"2.0","method":"notifications/initialized"}' >/dev/null

assets=$(call '{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"list_assets","arguments":{}}}')
id=$(printf '%s' "$assets" | sed -n 's/.*\\"id\\":\\"\([0-9a-f-]\{36\}\)\\".*/\1/p' | head -1)
[ -n "$id" ] || { echo "stub-agent: no asset in the library" >&2; exit 1; }

call '{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"add_clip_to_timeline","arguments":{"asset_id":"'"$id"'","source_in":14,"source_out":60}}}'
echo

printf '{"tool_calls":2,"turns":2}\n' >"$KERF_EVAL_STATS"
