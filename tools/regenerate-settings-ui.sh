#!/bin/sh
# Rebuild the checked-in GtkBuilder fallback from Blueprint sources.
set -eu
root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
cd "$root/apps/miuni-settings"
mkdir -p resources/ui-prebuilt
for source in resources/ui/*.blp; do
    target="resources/ui-prebuilt/$(basename "${source%.blp}").ui"
    blueprint-compiler compile "$source" --output "$target"
done
