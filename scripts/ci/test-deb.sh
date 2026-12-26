#!/usr/bin/env bash
# Installs the .deb in a clean container, starts the app under Xvfb and removes it again.
# Usage, as root inside the container:
#   test-deb.sh <directory-with-the-deb> <output-directory> <require-paint: true|false>
set -euo pipefail
dist=$1
output=$2
require_paint=$3
export DEBIAN_FRONTEND=noninteractive

apt-get update -q
# @NOTE: without recommended packages, so that a missing entry in Depends shows.
apt-get install -y -q --no-install-recommends "$dist"/*.deb
dpkg-query -W -f '${Package} ${Version}\nDepends: ${Depends}\n' dbased
if ldd /usr/bin/dbased | grep 'not found'; then echo 'unresolved libraries'; exit 1; fi

# @NOTE: a Vulkan driver (software, as the container has no GPU) and the tools of this test.
apt-get install -y -q --no-install-recommends mesa-vulkan-drivers xvfb xauth x11-utils \
    xdotool imagemagick desktop-file-utils appstream
desktop-file-validate /usr/share/applications/dbased.desktop
appstreamcli validate --no-net /usr/share/metainfo/*.metainfo.xml ||
    echo 'appstream reported the issues above'

useradd --create-home tester
install -d -o tester "$output"
cat >/tmp/start.sh <<'START'
set -euo pipefail
output=$1
require_paint=$2
export XDG_RUNTIME_DIR=/tmp/runtime
mkdir -m 700 "$XDG_RUNTIME_DIR"
dbased >"$output/app.log" 2>&1 &
app=$!
trap 'kill "$app" 2>/dev/null || true' EXIT
window=
for _ in $(seq 90); do
    kill -0 "$app" || { cat "$output/app.log"; echo 'the app exited'; exit 1; }
    window=$(xdotool search --onlyvisible --name '^DBased$' | head -n1) && break
    sleep 1
done
[[ -n $window ]] || { cat "$output/app.log"; echo 'no window appeared'; exit 1; }
sleep 15
kill -0 "$app" || { cat "$output/app.log"; echo 'the app exited'; exit 1; }
xprop -id "$window" WM_CLASS | tee "$output/window-properties.txt"
grep -q '"dbased"' "$output/window-properties.txt"
xprop -id "$window" -len 8 _NET_WM_ICON | grep -q 'CARDINAL'
import -window root "$output/window.png"
# @NOTE: a window that never painted is one flat colour. Software Vulkan from Mesa 22 and 23
# leaves it black under Xvfb, so the oldest releases only report it.
colors=$(identify -format '%k' "$output/window.png")
echo "colours on screen: $colors"
if [[ $require_paint == true ]] && ((colors < 16)); then echo 'the window did not paint'; exit 1; fi
cat "$output/app.log"
START
dpkg-query -W -f '${Package} ${Version}\n' mesa-vulkan-drivers
su tester -c "xvfb-run -a -s '-screen 0 1440x900x24' bash /tmp/start.sh '$output' '$require_paint'"

install -d -o tester /home/tester/.config/dbased
touch /home/tester/.config/dbased/sentinel
apt-get remove -y -q dbased
[[ ! -e /usr/bin/dbased ]]
[[ -e /home/tester/.config/dbased/sentinel ]]
echo 'installed, started and removed; settings kept'
