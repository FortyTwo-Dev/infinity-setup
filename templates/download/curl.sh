#!/usr/bin/env bash
# @module: download

# @verb: fetch
# @description: Download file
# @creates: @{dest}
curl -fSL @{curl_args} -o '@{dest}' '@{url}'

# @verb: verify
# @description: Verify SHA256 checksum
echo '@{sha256}'  '@{dest}' | sha256sum -c -

# @verb: verify-sha512
# @description: Verify SHA512 checksum
echo '@{sha512}'  '@{dest}' | sha512sum -c -
