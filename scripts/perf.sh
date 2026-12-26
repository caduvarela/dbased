#!/usr/bin/env bash
# Measures the release build on FakeCore inside a private Xvfb display and prints a table:
# frame times, start to first frame, resident memory and idle CPU. About a minute once built.
# Never touches the real desktop or the user's files (dev/README.md says what the numbers mean).
#
# Usage: scripts/perf.sh [frames|startup|idle]...   (default: all)
# Env:   SKIP_BUILD=1  STARTS=7  LP_NUM_THREADS=4 (software rasterizer threads)
set -euo pipefail

STARTS="${STARTS:-7}"
RUN_TIMEOUT=180

fail() { echo "perf: $*" >&2; exit 1; }

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
target_dir="${CARGO_TARGET_DIR:-$repo_root/target}"
# @NOTE: a copy, so a later ordinary release build does not replace the measured binary.
binary="$target_dir/release/dbased-perf"

command -v Xvfb >/dev/null || fail "Xvfb is not installed"
vulkan_icd="$(ls /usr/share/vulkan/icd.d/lvp_icd*.json 2>/dev/null | head -n1 || true)"
[ -n "$vulkan_icd" ] || fail "no lavapipe Vulkan driver (lvp_icd.json): install mesa-vulkan-drivers"

if [ -z "${SKIP_BUILD:-}" ]; then
  (cd "$repo_root" && cargo build --release -p dbased-app --features perf) || fail "build failed"
  cp "$target_dir/release/dbased" "$binary"
fi
[ -x "$binary" ] || fail "missing $binary (run without SKIP_BUILD)"

xvfb_pid=""
app_pid=""
workdir="$(mktemp -d)"
cleanup() {
  [ -z "$app_pid" ] || kill "$app_pid" 2>/dev/null || true
  [ -z "$xvfb_pid" ] || kill "$xvfb_pid" 2>/dev/null || true
  rm -rf "$workdir"
}
trap cleanup EXIT

start_display() {
  local number
  for number in $(seq 90 189); do
    [ -e "/tmp/.X11-unix/X$number" ] || [ -e "/tmp/.X$number-lock" ] || break
  done
  Xvfb ":$number" -screen 0 1920x1080x24 -nolisten tcp >"$workdir/xvfb.log" 2>&1 &
  xvfb_pid=$!
  for _ in $(seq 50); do
    [ -e "/tmp/.X11-unix/X$number" ] && break
    kill -0 "$xvfb_pid" 2>/dev/null || fail "Xvfb exited: $(cat "$workdir/xvfb.log")"
    sleep 0.1
  done
  [ -e "/tmp/.X11-unix/X$number" ] || fail "Xvfb :$number did not start"
  display=":$number"
}

# @NOTE: an empty HOME and no session bus, so nothing of the user's is read or written.
run_app() {
  local log="$1" run="$2"
  env -i PATH="$PATH" HOME="$workdir/home" XDG_RUNTIME_DIR="$workdir/home" LANG=C.UTF-8 \
    DISPLAY="$display" VK_ICD_FILENAMES="$vulkan_icd" LP_NUM_THREADS="${LP_NUM_THREADS:-4}" \
    timeout "$RUN_TIMEOUT" "$binary" --perf "$run" >"$log" 2>&1 &
  app_pid=$!
  wait "$app_pid" || fail "$run failed: $(tail -n 5 "$log")"
  app_pid=""
  ! grep -q '^perf error' "$log" || fail "$run: $(grep '^perf error' "$log")"
}

load() { cut -d' ' -f1-3 /proc/loadavg; }

memory_rows() {
  grep '^perf memory' "$1" | while IFS=$'\t' read -r _ moment resident anonymous; do
    printf '  %-34s %5s MB resident, %5s MB of it private (heap, stacks)\n' \
      "$moment" "$resident" "$anonymous"
  done
}

frames() {
  echo "Frames: input plus draw on the main thread, ms; 6 ms is one frame at 165 Hz (load $(load))"
  run_app "$workdir/frames.log" frames
  printf '  %-36s %6s | %7s %7s %7s | %7s %7s %7s\n' \
    "" frames "cpu p50" p95 max "wall p50" p95 max
  grep '^perf frame' "$workdir/frames.log" |
    while IFS=$'\t' read -r _ name count c50 c95 cmax w50 w95 wmax; do
      printf '  %-36s %6s | %7s %7s %7s | %7s %7s %7s\n' \
        "$name" "$count" "$c50" "$c95" "$cmax" "$w50" "$w95" "$wmax"
    done
  memory_rows "$workdir/frames.log"
  echo "  load after: $(load)"
}

startup() {
  local times=() number began ended
  for number in $(seq 0 "$STARTS"); do
    began="$(date +%s%3N)"
    run_app "$workdir/startup.log" startup
    ended="$(grep '^perf first-frame' "$workdir/startup.log" | cut -f2)"
    [ -n "$ended" ] || fail "no first frame"
    times+=("$((ended - began))")
  done
  local sorted
  # @NOTE: the first run has no shader cache yet, as on the first start after installing.
  echo "Start to first frame, ms, warm disk cache (load $(load))"
  echo "  first run, no shader cache: ${times[0]}"
  sorted="$(printf '%s\n' "${times[@]:1}" | sort -n)"
  echo "  then, over $STARTS runs: median $(sed -n "$(((STARTS + 1) / 2))p" <<<"$sorted")," \
    "min $(head -n1 <<<"$sorted"), max $(tail -n1 <<<"$sorted")"
}

idle() {
  local run label moment drawn percent rasterizer
  echo "Idle, two windows of 10 s (load $(load))"
  # @NOTE: compiling shaders with no cache takes memory that later starts do not.
  run_app "$workdir/warm.log" startup
  for run in idle-empty idle; do
    run_app "$workdir/$run.log" "$run"
    label="empty app"
    [ "$run" = idle-empty ] || label="query tab focused, small result"
    echo "  $label"
    grep '^perf idle' "$workdir/$run.log" |
      while IFS=$'\t' read -r _ moment drawn percent rasterizer; do
        printf '    %-18s %3s frames drawn, %5s%% of one core (software rasterizer apart: %s%%)\n' \
          "$moment" "$drawn" "$percent" "$rasterizer"
      done
    memory_rows "$workdir/$run.log"
  done
}

runs=("$@")
[ ${#runs[@]} -gt 0 ] || runs=(frames startup idle)
mkdir -p "$workdir/home"
chmod 700 "$workdir/home"
start_display
echo "dbased perf: $(uname -m), $(nproc) threads, $(date -I), software rendering (lavapipe)"
for run in "${runs[@]}"; do
  case "$run" in
    frames | startup | idle) "$run" ;;
    *) fail "unknown run $run" ;;
  esac
done
