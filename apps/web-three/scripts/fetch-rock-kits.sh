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

here="$(cd "$(dirname "$0")/.." && pwd)"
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
  out="$here/public/kits/$release"
  base="https://github.com/moritzbrantner/asset-tooling/releases/download/$release"
  tmp="$(mktemp -d)"
  curl -fsSL -o "$tmp/kit.tar" "$base/$tar"
  curl -fsSL -o "$tmp/kit.tar.sha256" "$base/$tar.sha256"
  expected="$(cut -d' ' -f1 "$tmp/kit.tar.sha256")"
  actual="$(sha256sum "$tmp/kit.tar" | cut -d' ' -f1)"
  if [ "$expected" != "$actual" ]; then
    echo "$tar: sha256 $actual, release says $expected" >&2
    rm -rf "$tmp"
    exit 1
  fi
  rm -rf "$out"
  mkdir -p "$out"
  tar -xf "$tmp/kit.tar" -C "$out"
  # The descriptor: each piece's levels, switch distances, bounds and collision.
  curl -fsSL -o "$out/descriptor.json" "$base/descriptor.json" 2>/dev/null || rm -f "$out/descriptor.json"
  rm -rf "$tmp"
  echo "$release ($actual, $(du -k "$out" | tail -1 | cut -f1) KiB) in $out"
done
