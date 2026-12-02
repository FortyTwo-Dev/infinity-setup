#!/usr/bin/env bash
# e2e-extract.sh — end-to-end test of the extract module, executed INSIDE
# the VM. Downloads a tar.gz served over a local HTTP server, then extracts
# it via a @{download.<name>.dest} cross-reference, and asserts the content.
#
# Expects: ~/infinity-setup (binary) and ~/templates/ already copied by
# `vm-test.sh up`.

set -euo pipefail

WORK=/tmp/isetup-e2e-extract
BIN="$HOME/infinity-setup"

source "$(dirname "$0")/lib.sh"
ensure_cmd python3
ensure_cmd curl
ensure_cmd tar

rm -rf "$WORK"
mkdir -p "$WORK/payload"

# Build a known archive.
echo "extract-me" > "$WORK/payload/hello.txt"
tar -czf "$WORK/payload.tar.gz" -C "$WORK/payload" hello.txt
SHA=$(sha256sum "$WORK/payload.tar.gz" | cut -d' ' -f1)

# Serve it over HTTP on localhost.
(cd "$WORK" && python3 -m http.server 8766 --bind 127.0.0.1 >/dev/null 2>&1 & echo $! > "$WORK/http.pid")
sleep 1
trap 'kill "$(cat "$WORK/http.pid")" 2>/dev/null || true' EXIT

# Manifest: download then extract, linked by @{download.payload.dest}.
cat > "$WORK/extract-test.isetup" <<EOF
[variable]
tmp = "$WORK"

[[download]]
name = "payload"
url = "http://127.0.0.1:8766/payload.tar.gz"
dest = "@{variable.tmp}/payload.tar.gz"
sha256 = "$SHA"

[[extract]]
source = "@{download.payload.dest}"
dest = "@{variable.tmp}/out"
EOF

cd "$HOME"
echo "--- plan ---"
"$BIN" plan "$WORK/extract-test.isetup"
echo "--- apply ---"
"$BIN" apply "$WORK/extract-test.isetup"

echo "--- apply (second run) ---"
"$BIN" apply "$WORK/extract-test.isetup" | tee "$WORK/second.log"
grep -q 'Extract tar archive (skipped:' "$WORK/second.log" ||
  { echo "the second apply did not skip the extraction" >&2; exit 1; }

# Assertions.
test -f "$WORK/out/hello.txt"
grep -q "extract-me" "$WORK/out/hello.txt"
echo "E2E_EXTRACT_OK"
