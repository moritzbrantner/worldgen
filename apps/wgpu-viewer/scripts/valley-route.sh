#!/usr/bin/env bash
# Fixed-route fly-through of the geological valley (#76) in the native viewer:
# for each tier, a timed and a capture run in the full-source reference mode,
# then in the runtime's conventional LOD mode (compared against the
# reference), with device memory sampled by nvidia-smi and a side-by-side MP4.
#
#   cargo build --release -p worldgen-wgpu-viewer
#   apps/wgpu-viewer/scripts/valley-route.sh OUT_DIR [TIER...]   # default: 1m 10m
#
# Environment: VIEWER (binary, default target/release/worldgen-wgpu-viewer),
# WORKERS (generation threads, default 6), MODES (default "reference lod"; add
# "cut-source cut" for render-engine's virtual geometry cut, #76), CUT_PIXELS
# (the cut's pixel error, default 1).
set -euo pipefail

out=${1:?usage: valley-route.sh OUT_DIR [TIER...]}
shift
tiers=("$@")
[ ${#tiers[@]} -gt 0 ] || tiers=(1m 10m)
viewer=${VIEWER:-${CARGO_TARGET_DIR:-target}/release/worldgen-wgpu-viewer}
workers=${WORKERS:-6}
read -r -a modes <<<"${MODES:-reference lod}"
cut_pixels=${CUT_PIXELS:-1}

# Peak device memory used during a command, minus the idle level before it.
run_sampled() {
    local dir=$1
    shift
    mkdir -p "$dir"
    local idle
    idle=$(nvidia-smi --query-gpu=memory.used --format=csv,noheader,nounits 2>/dev/null | head -1 || echo "")
    nvidia-smi --query-gpu=memory.used --format=csv,noheader,nounits -lms 200 >"$dir/gpu-memory.csv" 2>/dev/null &
    local sampler=$!
    "$@" >"$dir/stdout.json" 2>"$dir/stderr.log"
    kill "$sampler" 2>/dev/null || true
    wait "$sampler" 2>/dev/null || true
    if [ -n "$idle" ]; then
        local peak
        peak=$(sort -n "$dir/gpu-memory.csv" | tail -1)
        printf '{"idleMiB":%s,"peakMiB":%s,"peakAboveIdleMiB":%s}\n' "$idle" "$peak" $((peak - idle)) >"$dir/gpu-memory.json"
    else
        echo '{"unavailable":"nvidia-smi not found"}' >"$dir/gpu-memory.json"
    fi
}

for tier in "${tiers[@]}"; do
    for mode in "${modes[@]}"; do
        dir="$out/$tier/$mode"
        flags=(--valley "$tier" --workers "$workers")
        compare=()
        case "$mode" in
        reference) flags+=(--reference) ;;
        cut-source) flags+=(--cut-source) ;;
        cut) flags+=(--cut "$cut_pixels") ;;
        esac
        # Images compare within one renderer: lod against reference, cut against cut-source.
        base=reference
        [ "$mode" = cut ] && base=cut-source
        if [ "$mode" != reference ] && [ "$mode" != cut-source ] && [ -d "$out/$tier/$base/capture/frames" ]; then
            compare=(--compare "$out/$tier/$base/capture")
        fi
        echo "== $tier $mode: timed"
        run_sampled "$dir/timed" "$viewer" --route "$dir/timed" "${flags[@]}"
        echo "== $tier $mode: capture"
        run_sampled "$dir/capture" "$viewer" --route "$dir/capture" --capture "${flags[@]}" "${compare[@]}"
    done
    if [ -f "$out/$tier/reference/capture/route.mp4" ] && [ -f "$out/$tier/lod/capture/route.mp4" ]; then
        ffmpeg -y -loglevel error \
            -i "$out/$tier/reference/capture/route.mp4" -i "$out/$tier/lod/capture/route.mp4" \
            -filter_complex "[0:v][1:v]hstack=inputs=2[v]" -map "[v]" \
            -c:v libx264 -pix_fmt yuv420p -crf 20 "$out/$tier/reference-vs-lod.mp4"
    fi
    if [ -f "$out/$tier/cut-source/capture/route.mp4" ] && [ -f "$out/$tier/cut/capture/route.mp4" ]; then
        ffmpeg -y -loglevel error \
            -i "$out/$tier/cut-source/capture/route.mp4" -i "$out/$tier/cut/capture/route.mp4" \
            -filter_complex "[0:v][1:v]hstack=inputs=2[v]" -map "[v]" \
            -c:v libx264 -pix_fmt yuv420p -crf 20 "$out/$tier/cut-source-vs-cut.mp4"
    fi
done
