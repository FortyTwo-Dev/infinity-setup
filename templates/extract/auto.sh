#!/usr/bin/env bash
# @module: extract

# @verb: tar
# @description: Extract tar archive
mkdir -p '@{dest}' && tar -xf '@{source}' -C '@{dest}'

# @verb: zip
# @description: Extract zip archive
mkdir -p '@{dest}' && unzip -o '@{source}' -d '@{dest}'
