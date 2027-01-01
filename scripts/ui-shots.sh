#!/usr/bin/env bash
# Renders UI scenarios on FakeCore inside a private Xvfb display and saves PNGs to
# target/ui-shots/<scenario>-<theme>-<language>.png. Never touches the real desktop: DISPLAY and
# WAYLAND_DISPLAY are discarded and only the virtual display's root window is captured.
#
# Usage: scripts/ui-shots.sh [scenario...]        (default: every scenario)
# Env:   THEMES="dark light"  LANGUAGES="en pt-BR"  SHOT_TIMEOUT=40  SKIP_BUILD=1
#        SHOT_SIZE=1024x640 (window and screen; default 1440x900, then left out of the name)
set -euo pipefail

ALL_SCENARIOS="empty connected editor-result several-cursors look look-comfortable look-vivid browse browse-editing dialog-connection palette error-underline export-dialog export-excel export-json export-json-lines export-insert export-insert-named export-long export-long-open export-production background-running background-export-finished background-list connected-idle connection-picker in-transaction close-in-transaction run-tooltip browse-context result-context connection-context table-context menu-file menu-edit menu-view menu-go menu-connection menu-query menu-data menu-help save-conflict settings settings-format settings-limits tree-columns icon-tooltip key-tooltip theme-menu search search-query search-disconnected search-reveal suggest-tables suggest-columns suggest-missing result-many result-truncated selection-range selection-rows selection-column selection-copy-as selection-numbers production production-picker production-browse environment-form environment-menu confirm-write confirm-script confirm-preview confirm-export folders folder-menu foldered-connection-menu folder-name move-to-folder folder-drag folder-search folder-picker session-restored session-unknown session-not-loaded session-not-saving session-too-large session-quit session-turn-off session-production details-columns details-indexes details-keys details-triggers details-ddl details-ddl-incomplete details-routine details-unavailable details-narrow-420 details-narrow-520 details-narrow-700 details-narrow-ddl-420 details-narrow-ddl-520 details-narrow-ddl-700 value-json value-xml value-hex value-image value-cut value-narrow history history-failed history-script history-filter history-empty history-no-match history-damaged history-off dialog-mysql dialog-sqlite dialog-environment dialog-mysql-environment dialog-sqlite-environment dialog-production dialog-production-environment dialog-custom-environment dialog-errors dialog-environment-error dialog-tab-focus dialog-tls-encrypted dialog-tls-if-possible dialog-tls-off dialog-tls-unknown-authority dialog-tls-wrong-name dialog-tls-no-name dialog-tls-expired dialog-tls-not-yet-valid dialog-tls-self-signed dialog-tls-none-verified dialog-tls-none-encrypted dialog-tls-none-question dialog-tls-question dialog-tls-file-error dialog-tls-narrow notice-tls notice-tls-none notice-tls-narrow ssh-tab-off ssh-tab ssh-tab-key-file ssh-tab-password ssh-tab-errors ssh-tab-narrow ssh-unreachable ssh-login-refused ssh-forwarding ssh-target ssh-unsupported ssh-secret-password ssh-secret-passphrase ssh-host-unknown ssh-host-strict ssh-host-changed ssh-host-forget ssh-host-changed-system ssh-host-revoked ssh-host-narrow ssh-notice tls-here tls-here-question tls-here-notice transaction-open transaction-old transaction-aborted transaction-mode-menu transaction-settings transaction-close transaction-close-several transaction-implicit transaction-narrow portion-more portion-loading portion-runs-again portion-all portion-counting table-estimate table-counted portion-narrow grid-sorted grid-sorted-result grid-header-menu grid-load-all grid-load-all-ask grid-json grid-json-read parameters-text parameters-ask parameters-filled parameters-empty parameters-menu parameters-name parameters-strip parameters-confirm parameters-history parameters-narrow parameters-confirm-narrow ask-delete-connection ask-discard ask-clear-history ask-history-off ask-all-columns preview-changes about-box password-prompt lost-changes share-export share-export-done share-import share-import-replace share-import-done share-import-error update-question update-announced update-offer update-page-only update-downloading update-ready update-package update-newest update-settings keys-arrow keys-filtered keys-several tree-groups tree-groups-mysql tree-groups-ddl tree-groups-menu"
THEMES="${THEMES:-dark light}"
LANGUAGES="${LANGUAGES:-en pt-BR}"
SHOT_TIMEOUT="${SHOT_TIMEOUT:-40}"
READY_MARKER="DBASED_SHOT_READY"
export DBASED_SHOT_SIZE="${SHOT_SIZE:-1440x900}"

fail() { echo "ui-shots: $*" >&2; exit 1; }

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
target_dir="${CARGO_TARGET_DIR:-$repo_root/target}"
output_dir="$target_dir/ui-shots"
binary="$target_dir/debug/dbased"

command -v Xvfb >/dev/null || fail "Xvfb is not installed"
command -v import >/dev/null || fail "ImageMagick 'import' is not installed"
vulkan_icd="$(ls /usr/share/vulkan/icd.d/lvp_icd*.json 2>/dev/null | head -n1 || true)"
[ -n "$vulkan_icd" ] || fail "no lavapipe Vulkan driver (lvp_icd.json): install mesa-vulkan-drivers"

if [ -z "${SKIP_BUILD:-}" ]; then
  (cd "$repo_root" && cargo build -p dbased-app --features fake-core) || fail "build failed"
fi
[ -x "$binary" ] || fail "missing $binary (build with --features fake-core)"

scenarios=("$@")
[ ${#scenarios[@]} -gt 0 ] || read -r -a scenarios <<<"$ALL_SCENARIOS"
mkdir -p "$output_dir"

xvfb_pid=""
app_pid=""
workdir="$(mktemp -d)"
cleanup() {
  [ -z "$app_pid" ] || kill "$app_pid" 2>/dev/null || true
  [ -z "$xvfb_pid" ] || kill "$xvfb_pid" 2>/dev/null || true
  rm -rf "$workdir"
}
trap cleanup EXIT

# A free display number, never :0.
free_display() {
  local number
  for number in $(seq 90 189); do
    if [ ! -e "/tmp/.X11-unix/X$number" ] && [ ! -e "/tmp/.X$number-lock" ]; then
      echo "$number"
      return 0
    fi
  done
  return 1
}

shoot() {
  local scenario="$1" theme="$2" language="$3" number log name
  name="$scenario-$theme-$language${SHOT_SIZE:+-$SHOT_SIZE}"
  number="$(free_display)" || fail "no free X display number"
  log="$workdir/$name.log"
  Xvfb ":$number" -screen 0 "${DBASED_SHOT_SIZE}x24" -nolisten tcp >"$workdir/xvfb.log" 2>&1 &
  xvfb_pid=$!
  for _ in $(seq 50); do
    [ -e "/tmp/.X11-unix/X$number" ] && break
    kill -0 "$xvfb_pid" 2>/dev/null || fail "Xvfb exited: $(cat "$workdir/xvfb.log")"
    sleep 0.1
  done
  [ -e "/tmp/.X11-unix/X$number" ] || fail "Xvfb :$number did not start"

  env -u WAYLAND_DISPLAY -u XDG_SESSION_TYPE DISPLAY=":$number" \
    VK_ICD_FILENAMES="$vulkan_icd" \
    "$binary" --scenario "$scenario" --theme "$theme" --language "$language" >"$log" 2>&1 &
  app_pid=$!

  local waited=0
  until grep -q "$READY_MARKER" "$log" 2>/dev/null; do
    kill -0 "$app_pid" 2>/dev/null || fail "app exited early for $name: $(tail -n 5 "$log")"
    [ "$waited" -lt $((SHOT_TIMEOUT * 10)) ] || fail "timeout waiting for $name: $(tail -n 5 "$log")"
    sleep 0.1
    waited=$((waited + 1))
  done
  sleep 0.3

  DISPLAY=":$number" import -window root "$output_dir/$name.png" \
    || fail "capture failed for $name"
  echo "ui-shots: $output_dir/$name.png"

  kill "$app_pid" 2>/dev/null || true
  wait "$app_pid" 2>/dev/null || true
  app_pid=""
  kill "$xvfb_pid" 2>/dev/null || true
  wait "$xvfb_pid" 2>/dev/null || true
  xvfb_pid=""
}

for scenario in "${scenarios[@]}"; do
  for theme in $THEMES; do
    for language in $LANGUAGES; do
      shoot "$scenario" "$theme" "$language"
    done
  done
done
