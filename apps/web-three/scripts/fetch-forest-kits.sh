#!/usr/bin/env bash
# Fetches asset-tooling's Greyhaven tree, pine and nature kits (their rolling releases, followed by
# branch) for the forests (#155): broadleaves grown by space colonisation with twig-cluster crowns
# (asset-tooling#1015, #1020), whorled conifers with sprig sprays (#1016), three individuals per
# species with `_WIND` weights, the nature kit's bushes, the woodland bushes, the old-growth,
# forest-floor and deadwood kits of the understory, and the ivy and moss kits that climb the
# trunks, walls and rocks (docs/ivy-and-moss.md). The page serves them from
# public/kits/<release>, and the native viewer reads the same directories. The trees and bushes are
# drawn from these kits alone: without one the viewer stops and the page shows an error naming this
# script (#194).
#
#   apps/web-three/scripts/fetch-forest-kits.sh                   # all of them
#   apps/web-three/scripts/fetch-forest-kits.sh greyhaven-pines   # only the named ones
set -euo pipefail

here="$(cd "$(dirname "$0")/.." && pwd)"
releases=("$@")
[ ${#releases[@]} -gt 0 ] || releases=(greyhaven-trees greyhaven-pines greyhaven-nature woodland-bushes
  greyhaven-old-growth greyhaven-forest-floor greyhaven-deadwood ivy moss)

for release in "${releases[@]}"; do
  case "$release" in
    greyhaven-trees) tar=greyhaven-trees.kit.tar ;;
    greyhaven-pines) tar=greyhaven-pines.kit.tar ;;
    greyhaven-nature) tar=greyhaven.nature.tar ;;
    woodland-bushes) tar=woodland-bushes.kit.tar ;;
    greyhaven-old-growth) tar=greyhaven-old-growth.kit.tar ;;
    greyhaven-forest-floor) tar=greyhaven-forest-floor.kit.tar ;;
    greyhaven-deadwood) tar=greyhaven-deadwood.kit.tar ;;
    ivy) tar=ivy.kit.tar ;;
    moss) tar=moss.kit.tar ;;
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
  # The tree kits' descriptor: individuals, wind weights and each level's switch distance.
  curl -fsSL -o "$out/descriptor.json" "$base/descriptor.json" 2>/dev/null || rm -f "$out/descriptor.json"
  # A release without one (greyhaven-nature): the manifest's descriptor attachment, which
  # render-engine's kit reader reads, so the WebGL 2 lane's loader reads the same.
  if [ ! -f "$out/descriptor.json" ]; then
    attachment=$(jq -r '[.assets[].attachments[]? | select(.mediaType == "application/json") | select(((.name // "") | endswith("descriptor")) or ((.source.kind // "") | endswith("descriptor"))) | .path][0] // empty' "$out/manifest.json")
    if [ -n "$attachment" ]; then cp "$out/$attachment" "$out/descriptor.json"; fi
  fi
  rm -rf "$tmp"
  echo "$release ($actual, $(du -k "$out" | tail -1 | cut -f1) KiB) in $out"
done
