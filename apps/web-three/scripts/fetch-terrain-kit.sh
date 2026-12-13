#!/usr/bin/env bash
# Fetches asset-tooling's greyhaven-terrain set (its rolling release, followed by branch) for the
# textured ground (#127, docs/ground-dressing.md): scanned CC0 ground materials (grass, forest
# litter, gravel, rock and others) in KTX2, colour with height in alpha, normal and ARM, and the
# terrain descriptor of each layer's tile size and mean colour. The native viewer and both browser
# lanes read public/kits/greyhaven-terrain; without it the viewer stops and the page shows an error
# naming this script (#194). `--plain-ground` and `?ground=plain` keep the vertex colours instead.
set -euo pipefail

here="$(cd "$(dirname "$0")/.." && pwd)"
out="$here/public/kits/greyhaven-terrain"
base="https://github.com/moritzbrantner/asset-tooling/releases/download/greyhaven-terrain"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

curl -fsSL -o "$tmp/set.tar" "$base/greyhaven.terrain.tar"
curl -fsSL -o "$tmp/set.tar.sha256" "$base/greyhaven.terrain.tar.sha256"
expected="$(cut -d' ' -f1 "$tmp/set.tar.sha256")"
actual="$(sha256sum "$tmp/set.tar" | cut -d' ' -f1)"
if [ "$expected" != "$actual" ]; then
  echo "greyhaven.terrain.tar: sha256 $actual, release says $expected" >&2
  exit 1
fi

rm -rf "$out"
mkdir -p "$out"
tar -xf "$tmp/set.tar" -C "$out"
# The terrain descriptor ships as the grass scene's attachment; the readers take it from here.
descriptor="$(find "$out/attachments" -name '*.json' -exec grep -l 'greyhaven-terrain-descriptor-v1' {} + | head -1)"
if [ -z "$descriptor" ]; then
  echo "greyhaven-terrain: no terrain descriptor among the attachments" >&2
  exit 1
fi
cp "$descriptor" "$out/descriptor.json"
echo "greyhaven terrain ($actual) in $out"
