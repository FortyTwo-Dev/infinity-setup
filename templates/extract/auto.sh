#!/usr/bin/env bash
# @module: extract

# @verb: tar
# @description: Extract tar archive
# @creates: @{dest}
mkdir -p '@{dest}' && tar -xf '@{source}' -C '@{dest}'

# @verb: zip
# @description: Extract zip archive
# @creates: @{dest}
mkdir -p '@{dest}' && unzip -o '@{source}' -d '@{dest}'
