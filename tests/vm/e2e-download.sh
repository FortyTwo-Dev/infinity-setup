#!/usr/bin/env bash
# e2e-download.sh — end-to-end test of the download module, executed INSIDE
# the VM (not on the host). Serves a known payload over a local HTTP server,
# applies a generated .isetup manifest, and asserts the file arrived intact
# and the sha256 check ran.
#
# Expects: ~/infinity-setup (binary) and ~/templates/ (module contracts)
# already copied by `vm-test.sh up`.

set -euo pipefail

WORK=/tmp/isetup-e2e
BIN="$HOME/infinity-setup"

source "$(dirname "$0")/lib.sh"
ensure_cmd python3
ensure_cmd curl

rm -rf "$WORK"
mkdir -p "$WORK"

# Known payload + its checksum.
echo "infinity-setup e2e download payload" > "$WORK/payload.txt"
SHA=$(sha256sum "$WORK/payload.txt" | cut -d' ' -f1)

# Serve the payload over HTTP on localhost.
(cd "$WORK" && python3 -m http.server 8765 --bind 127.0.0.1 >/dev/null 2>&1 & echo $! > "$WORK/http.pid")
sleep 1
trap 'kill "$(cat "$WORK/http.pid")" 2>/dev/null || true' EXIT

# Generate the manifest with the real checksum.
cat > "$WORK/download-test.isetup" <<EOF
[variable]
tmp_dir = "$WORK"

[[download]]
name = "payload"
url = "http://127.0.0.1:8765/payload.txt"
dest = "@{variable.tmp_dir}/downloaded.txt"
sha256 = "$SHA"
EOF

cd "$HOME"
echo "--- plan ---"
"$BIN" plan "$WORK/download-test.isetup"
echo "--- apply ---"
"$BIN" apply "$WORK/download-test.isetup"

echo "--- apply (second run) ---"
"$BIN" apply "$WORK/download-test.isetup" | tee "$WORK/second.log"
grep -q 'Download file (skipped:' "$WORK/second.log" ||
  { echo "the second apply did not skip the download" >&2; exit 1; }

# Assertions.
test -f "$WORK/downloaded.txt"
cmp "$WORK/payload.txt" "$WORK/downloaded.txt"
echo "E2E_DOWNLOAD_OK"
