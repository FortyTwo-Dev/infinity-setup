#!/usr/bin/env bash
# @module: download

# @verb: fetch
# @description: Download file
# @creates: @{dest}
curl -fSL -o '@{dest}' '@{url}'

# @verb: verify
# @description: Verify SHA256 checksum
echo '@{sha256}'  '@{dest}' | sha256sum -c -
