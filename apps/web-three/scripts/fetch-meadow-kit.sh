#!/usr/bin/env bash
# Fetches asset-tooling's greyhaven-meadow kit (its rolling release, followed by branch) for
# Grass Lab's meadow (#125). The page serves it from public/kits/greyhaven-meadow, and the
# native viewer reads the same directory. Without it the page shows an error naming this script,
# and the viewer stops while grass is on (#194).
set -euo pipefail

here="$(cd "$(dirname "$0")/.." && pwd)"
out="$here/public/kits/greyhaven-meadow"
base="https://github.com/moritzbrantner/asset-tooling/releases/download/greyhaven-meadow"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

curl -fsSL -o "$tmp/kit.tar" "$base/greyhaven-meadow.kit.tar"
curl -fsSL -o "$tmp/kit.tar.sha256" "$base/greyhaven-meadow.kit.tar.sha256"
expected="$(cut -d' ' -f1 "$tmp/kit.tar.sha256")"
actual="$(sha256sum "$tmp/kit.tar" | cut -d' ' -f1)"
if [ "$expected" != "$actual" ]; then
  echo "greyhaven-meadow.kit.tar: sha256 $actual, release says $expected" >&2
  exit 1
fi

rm -rf "$out"
mkdir -p "$out"
tar -xf "$tmp/kit.tar" -C "$out"
curl -fsSL -o "$out/descriptor.json" "$base/descriptor.json"
echo "greyhaven-meadow kit ($actual) in $out"
