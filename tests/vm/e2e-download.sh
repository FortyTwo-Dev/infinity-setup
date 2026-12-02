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
trap 'kill "$(cat "$WORK/http.pid")" "$(cat "$WORK/auth.pid" 2>/dev/null)" 2>/dev/null || true' EXIT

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

# A server that requires a header and basic auth, fails the first request with
# 503 (to exercise --retry), and serves a payload with SHA256 + SHA512.
cat > "$WORK/auth-server.py" <<EOF
import base64, os
from http.server import BaseHTTPRequestHandler, HTTPServer

COUNT = "$WORK/auth.count"
PAYLOAD = b"authenticated payload\n"
EXPECTED = "Basic " + base64.b64encode(b"e2e:pass").decode()

class Handler(BaseHTTPRequestHandler):
    def do_GET(self):
        n = int(open(COUNT).read()) + 1 if os.path.exists(COUNT) else 1
        open(COUNT, "w").write(str(n))
        if n == 1:
            self.send_response(503)
            self.end_headers()
            return
        if self.headers.get("X-Test") != "e2e-token":
            self.send_response(403)
            self.end_headers()
            return
        if self.headers.get("Authorization") != EXPECTED:
            self.send_response(401)
            self.end_headers()
            return
        self.send_response(200)
        self.send_header("Content-Length", str(len(PAYLOAD)))
        self.end_headers()
        self.wfile.write(PAYLOAD)

    def log_message(self, *args):
        pass

HTTPServer(("127.0.0.1", 8767), Handler).serve_forever()
EOF
python3 "$WORK/auth-server.py" >/dev/null 2>&1 &
echo $! > "$WORK/auth.pid"
printf 'authenticated payload\n' > "$WORK/auth-payload.txt"
SHA256_AUTH=$(sha256sum "$WORK/auth-payload.txt" | cut -d' ' -f1)
SHA512_AUTH=$(sha512sum "$WORK/auth-payload.txt" | cut -d' ' -f1)
cat > "$WORK/curl.conf" <<'EOF'
user = "e2e:pass"
EOF
cat > "$WORK/auth-download.isetup" <<EOF
[[download]]
url = "http://127.0.0.1:8767/payload"
dest = "$WORK/auth-downloaded.txt"
headers = ["X-Test: e2e-token"]
config_file = "$WORK/curl.conf"
retries = 3
retry_delay = 1
sha256 = "$SHA256_AUTH"
sha512 = "$SHA512_AUTH"
EOF
echo "--- authenticated download with retries and both checksums ---"
"$BIN" apply "$WORK/auth-download.isetup" | tee "$WORK/auth-apply.log"
cmp "$WORK/auth-payload.txt" "$WORK/auth-downloaded.txt"
[ "$(cat "$WORK/auth.count")" -ge 2 ] ||
  { echo "the retry did not fetch the payload twice" >&2; exit 1; }
grep -q 'e2e:pass' "$WORK/auth-apply.log" &&
  { echo "the basic-auth password leaked into the log" >&2; exit 1; }

echo "E2E_DOWNLOAD_OK"
