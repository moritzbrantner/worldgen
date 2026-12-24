#!/usr/bin/env bash
# Fetches asset-tooling's modular outpost-kit (its rolling release, followed by branch) for the
# buildings that stand where the overhang arches stood (#126): the modules, their KTX2 textures and
# the descriptor with the compositions. The page serves public/kits/outpost and the native viewer
# reads it; the buildings are drawn from it alone, and without it the viewer stops and the page
# shows an error naming this script (#194). Their collision massing is collision only.
set -euo pipefail

# shellcheck source=kit-release.sh
source "$(dirname "$0")/kit-release.sh"

fetch_release outpost-kit outpost.kit.tar outpost
fetch_descriptor
bun "$(dirname "$0")/interior-kit.ts" install "$out"
echo "outpost kit ($actual) in $out"
