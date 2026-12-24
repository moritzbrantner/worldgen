# shellcheck shell=bash
# Fetching one of asset-tooling's rolling releases, for the fetch-*.sh scripts beside this file,
# which source it. It alone names the repository the kits come from and the directory they go to;
# each script names its releases, their tars and where their descriptor is.

kit_releases="https://github.com/moritzbrantner/asset-tooling/releases/download"
# The page serves this directory and the native viewer reads it (`fetched_dir` in
# crates/worldgen-scene/src/kits.rs), one directory per release.
kit_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)/public/kits"

# fetch_release RELEASE TAR [DIRECTORY]: downloads TAR, checks it against the release's sha256 and
# unpacks it in place of kit_root/DIRECTORY (by default RELEASE), which stays as it was when the
# download or the check fails. Sets `base` (the release's address), `out` (the directory) and
# `actual` (the tar's sha256) for the caller.
fetch_release() {
  local release="$1" tar="$2" expected
  base="$kit_releases/$release"
  out="$kit_root/${3:-$release}"
  tmp="$(mktemp -d)"
  trap 'rm -rf "$tmp"' EXIT
  curl -fsSL -o "$tmp/kit.tar" "$base/$tar"
  curl -fsSL -o "$tmp/kit.tar.sha256" "$base/$tar.sha256"
  expected="$(cut -d' ' -f1 "$tmp/kit.tar.sha256")"
  actual="$(sha256sum "$tmp/kit.tar" | cut -d' ' -f1)"
  if [ "$expected" != "$actual" ]; then
    echo "$tar: sha256 $actual, release says $expected" >&2
    exit 1
  fi
  rm -rf "$out"
  mkdir -p "$out"
  tar -xf "$tmp/kit.tar" -C "$out"
  rm -rf "$tmp"
}

# fetch_descriptor [NAME]: the release's descriptor (by default descriptor.json) as the kit's
# descriptor.json. Fails where the release has none.
fetch_descriptor() {
  curl -fsSL -o "$out/descriptor.json" "$base/${1:-descriptor.json}"
}

# The same for a kit whose release may have none.
fetch_optional_descriptor() {
  fetch_descriptor 2>/dev/null || rm -f "$out/descriptor.json"
}

# What a script that fetches several kits says of each.
report_release() {
  echo "$1 ($actual, $(du -k "$out" | tail -1 | cut -f1) KiB) in $out"
}
