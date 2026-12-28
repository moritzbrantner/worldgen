#!/usr/bin/env bash
# Fetches asset-tooling's generic humanoid body and its garment library (their rolling releases,
# followed by branch) for the player's figure (docs/player.md). The page serves them from
# public/kits/ and shows an error naming this script without them (#194). A visitor's browser
# downloads only the body, the clips and the garments worn, not the whole kits.
set -euo pipefail

# shellcheck source=kit-release.sh
source "$(dirname "$0")/kit-release.sh"

fetch_release humanoid-body-male humanoid.body.male.tar
report_release "humanoid-body-male"
fetch_release humanoid-clothing humanoid-clothing.kit.tar
report_release "humanoid-clothing"
