#!/usr/bin/env bash
# Fetches asset-tooling's modular outpost-kit (its rolling release, followed by branch) for the
# buildings that stand where the overhang arches stood (#126): the modules, their KTX2 textures and
# the descriptor with the compositions. The page serves public/kits/outpost and the native viewer
# reads it; the buildings are drawn from it alone, and without it the viewer stops and the page
# shows an error naming this script (#194). Their collision massing is collision only.
set -euo pipefail

here="$(cd "$(dirname "$0")/.." && pwd)"
out="$here/public/kits/outpost"
base="https://github.com/moritzbrantner/asset-tooling/releases/download/outpost-kit"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

curl -fsSL -o "$tmp/kit.tar" "$base/outpost.kit.tar"
curl -fsSL -o "$tmp/kit.tar.sha256" "$base/outpost.kit.tar.sha256"
expected="$(cut -d' ' -f1 "$tmp/kit.tar.sha256")"
actual="$(sha256sum "$tmp/kit.tar" | cut -d' ' -f1)"
if [ "$expected" != "$actual" ]; then
  echo "outpost.kit.tar: sha256 $actual, release says $expected" >&2
  exit 1
fi

rm -rf "$out"
mkdir -p "$out"
tar -xf "$tmp/kit.tar" -C "$out"
curl -fsSL -o "$out/descriptor.json" "$base/descriptor.json"
bun "$here/scripts/interior-kit.ts" install "$out"
echo "outpost kit ($actual) in $out"
