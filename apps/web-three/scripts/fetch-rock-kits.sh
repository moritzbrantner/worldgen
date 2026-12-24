#!/usr/bin/env bash
# Fetches asset-tooling's rock kits (their rolling releases, followed by branch) for the rocks
# (docs/rocks.md, #127): limestone outcrops, ledges, fallen blocks and scree; water-worn river
# stones, cobbles, bank stones and gravel; the crag kit's freestanding outcrops and talus; and the
# Greyhaven old-growth kit, whose mossy boulder, mossy stones and pebbles the rocks draw. The
# page serves them from public/kits/<release>, and the native viewer reads the same directories.
# The rocks are drawn from these kits alone: without one the viewer stops and the page shows an
# error naming this script (#194).
#
#   apps/web-three/scripts/fetch-rock-kits.sh                  # all four
#   apps/web-three/scripts/fetch-rock-kits.sh river-stones     # only the named ones
set -euo pipefail

# shellcheck source=kit-release.sh
source "$(dirname "$0")/kit-release.sh"

releases=("$@")
[ ${#releases[@]} -gt 0 ] || releases=(limestone-rocks river-stones crag-kit greyhaven-old-growth)

for release in "${releases[@]}"; do
  case "$release" in
    limestone-rocks) tar=limestone-rocks.kit.tar ;;
    river-stones) tar=river-stones.kit.tar ;;
    crag-kit) tar=crag.kit.tar ;;
    greyhaven-old-growth) tar=greyhaven-old-growth.kit.tar ;;
    *)
      echo "unknown kit $release" >&2
      exit 2
      ;;
  esac
  fetch_release "$release" "$tar"
  # The descriptor: each piece's levels, switch distances, bounds and collision.
  fetch_optional_descriptor
  report_release "$release"
done
