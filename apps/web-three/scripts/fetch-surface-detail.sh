#!/usr/bin/env bash
# Fetches asset-tooling's surface-detail set (its rolling release, followed by branch; asset-tooling
# #1007) for the ground and rock dressing (#127): tiling detail normal maps per material class in
# KTX2 (UASTC) with the descriptor of their recommended scale and strength. The native viewer and
# both browser lanes read public/kits/surface-detail; without it the viewer stops and the page
# shows an error naming this script (#194).
set -euo pipefail

here="$(cd "$(dirname "$0")/.." && pwd)"
out="$here/public/kits/surface-detail"
base="https://github.com/moritzbrantner/asset-tooling/releases/download/surface-detail"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

curl -fsSL -o "$tmp/set.tar" "$base/surface-detail.tar"
curl -fsSL -o "$tmp/set.tar.sha256" "$base/surface-detail.tar.sha256"
expected="$(cut -d' ' -f1 "$tmp/set.tar.sha256")"
actual="$(sha256sum "$tmp/set.tar" | cut -d' ' -f1)"
if [ "$expected" != "$actual" ]; then
  echo "surface-detail.tar: sha256 $actual, release says $expected" >&2
  exit 1
fi

rm -rf "$out"
mkdir -p "$out"
tar -xf "$tmp/set.tar" -C "$out"
curl -fsSL -o "$out/descriptor.json" "$base/surface-detail.descriptor.json"
echo "surface detail ($actual) in $out"
