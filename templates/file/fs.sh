#!/usr/bin/env bash
# @module: file

# @verb: write
# @dest: @{dest}
# @description: Write file content
@{content}

# @verb: mkdir
# @description: Create directory
mkdir -p '@{dest}'

# @verb: copy
# @description: Copy file or directory
cp -r '@{source}' '@{dest}'

# @verb: move
# @description: Move file or directory
mv '@{source}' '@{dest}'

# @verb: symlink
# @description: Create symbolic link (source = target, dest = link name)
ln -sfn '@{source}' '@{dest}'

# @verb: mode
# @description: Set permissions
chmod -- '@{mode}' '@{dest}'

# @verb: owner
# @description: Set owner
# @requires: sudo
chown -h -- '@{owner}' '@{dest}'
