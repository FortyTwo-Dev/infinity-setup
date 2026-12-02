#!/usr/bin/env bash
# @module: file

# @verb: write
# @dest: @{dest}
# @description: Write file content
@{content}

# @verb: block
# @dest: @{dest}
# @description: Manage a block in @{dest}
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

# @verb: remove
# @description: Remove a file or symlink
# @requires: sudo
rm -f -- '@{dest}'

# @verb: remove-dir
# @description: Remove a directory recursively
# @requires: sudo
rm -rf -- '@{dest}'

# @verb: mode
# @description: Set permissions
chmod -- '@{mode}' '@{dest}'

# @verb: owner
# @description: Set owner
# @requires: sudo
chown -h -- '@{owner}' '@{dest}'

# @verb: mode-recursive
# @description: Set permissions recursively
chmod -R -- '@{mode}' '@{dest}'

# @verb: owner-recursive
# @description: Set owner recursively
# @requires: sudo
chown -Rh -- '@{owner}' '@{dest}'
