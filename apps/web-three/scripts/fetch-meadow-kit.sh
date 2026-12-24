#!/usr/bin/env bash
# Fetches asset-tooling's greyhaven-meadow kit (its rolling release, followed by branch) for
# Grass Lab's meadow (#125). The page serves it from public/kits/greyhaven-meadow, and the
# native viewer reads the same directory. Without it the page shows an error naming this script,
# and the viewer stops while grass is on (#194).
set -euo pipefail

# shellcheck source=kit-release.sh
source "$(dirname "$0")/kit-release.sh"

fetch_release greyhaven-meadow greyhaven-meadow.kit.tar
fetch_descriptor
echo "greyhaven-meadow kit ($actual) in $out"
