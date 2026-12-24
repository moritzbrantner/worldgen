#!/usr/bin/env bash
# Fetches asset-tooling's surface-detail set (its rolling release, followed by branch; asset-tooling
# #1007) for the ground and rock dressing (#127): tiling detail normal maps per material class in
# KTX2 (UASTC) with the descriptor of their recommended scale and strength. The native viewer and
# both browser lanes read public/kits/surface-detail; without it the viewer stops and the page
# shows an error naming this script (#194).
set -euo pipefail

# shellcheck source=kit-release.sh
source "$(dirname "$0")/kit-release.sh"

fetch_release surface-detail surface-detail.tar
fetch_descriptor surface-detail.descriptor.json
echo "surface detail ($actual) in $out"
