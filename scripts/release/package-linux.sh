#!/usr/bin/env bash
# Builds the .deb and the portable tar.gz from a release binary.
# Usage: package-linux.sh <binary> <third-party-licenses> <output-directory>
# Needs dpkg-dev and jq, and the repository root as working directory.
set -euo pipefail
binary=$1
licenses=$2
output=$(mkdir -p "$3" && cd "$3" && pwd)

version=$(scripts/release/version.sh)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

stripped=$work/dbased
cp "$binary" "$stripped"
strip "$stripped"

portable=$work/dbased-$version-linux-x64
mkdir -p "$portable"
install -m 755 "$stripped" "$portable/dbased"
install -m 644 LICENSE README.md packaging/linux/dbased.desktop "$portable/"
install -m 644 "$licenses" "$portable/THIRD-PARTY-LICENSES.txt"
install -m 644 assets/icon/png/dbased-256.png "$portable/dbased.png"
tar -C "$work" --owner=0 --group=0 -czf "$output/dbased-$version-linux-x64.tar.gz" \
    "dbased-$version-linux-x64"

root=$work/deb
share=$root/usr/share
install -D -m 755 "$stripped" "$root/usr/bin/dbased"
install -D -m 644 packaging/linux/dbased.desktop "$share/applications/dbased.desktop"
install -D -m 644 packaging/linux/dbased.metainfo.xml \
    "$share/metainfo/io.github.caduvarela.dbased.metainfo.xml"
for size in 16 20 24 32 40 48 64 128 256 512; do
    install -D -m 644 "assets/icon/png/dbased-$size.png" \
        "$share/icons/hicolor/${size}x$size/apps/dbased.png"
done
install -D -m 644 assets/icon/dbased.svg "$share/icons/hicolor/scalable/apps/dbased.svg"
install -D -m 644 LICENSE "$share/doc/dbased/copyright"
install -D -m 644 "$licenses" "$share/doc/dbased/THIRD-PARTY-LICENSES.txt"

# @NOTE: dpkg-shlibdeps derives the linked libraries and the minimum glibc from the binary, but
# cannot see what GPUI loads or reads at run time: Vulkan, EGL, Wayland, a font and the system
# root certificates.
mkdir -p "$work/shlibs/debian"
printf 'Source: dbased\n\nPackage: dbased\nArchitecture: amd64\n' >"$work/shlibs/debian/control"
linked=$(cd "$work/shlibs" && dpkg-shlibdeps -O "$root/usr/bin/dbased" 2>/dev/null)
linked=${linked#shlibs:Depends=}
loaded='libvulkan1, libegl1, libwayland-client0, libwayland-egl1, ca-certificates'
fonts='fonts-dejavu-core | fonts-liberation | fonts-noto-core'

mkdir -p "$root/DEBIAN"
cat >"$root/DEBIAN/control" <<CONTROL
Package: dbased
Version: $version
Architecture: amd64
Maintainer: DBased maintainers <caduvarela@users.noreply.github.com>
Installed-Size: $(du -sk "$root/usr" | cut -f1)
Depends: $linked, $loaded, $fonts
Recommends: mesa-vulkan-drivers, xdg-desktop-portal, gnome-keyring | keepassxc
Section: database
Priority: optional
Homepage: https://github.com/caduvarela/dbased
Description: desktop SQL client for PostgreSQL, MySQL and SQLite
 A native SQL client with a schema explorer, an editor with tabs, a virtualized
 result grid, row editing with a preview, and CSV export.
CONTROL
(cd "$root" && find usr -type f -print0 | sort -z | xargs -0 md5sum >DEBIAN/md5sums)
chmod 755 "$root/DEBIAN"
dpkg-deb --root-owner-group --build "$root" "$output/dbased_${version}_amd64.deb"
