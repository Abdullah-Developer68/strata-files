#!/bin/bash
# Builds dist/strata-files_VERSION_ARCH.deb. Pass --no-build to package the last release build.
set -euo pipefail
umask 022
cd "$(dirname "$0")/.."

name=strata-files
id=dev.strata.Files
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
arch=$(dpkg --print-architecture)
export SOURCE_DATE_EPOCH=${SOURCE_DATE_EPOCH:-$(date +%s)}

[ "${1:-}" = --no-build ] || cargo build --release --locked
bin=${CARGO_TARGET_DIR:-target}/release/$name

root=$(mktemp -d)
trap 'rm -rf "$root"' EXIT
chmod 755 "$root"
put() { install -Dm"$1" "$2" "$root/$3"; }

put 755 "$bin" usr/bin/$name
put 644 packaging/$id.desktop usr/share/applications/$id.desktop
put 644 packaging/$id.metainfo.xml usr/share/metainfo/$id.metainfo.xml
put 644 packaging/icons/$id.svg usr/share/icons/hicolor/scalable/apps/$id.svg
for png in packaging/icons/*/$id.png; do
  size=$(basename "$(dirname "$png")")
  put 644 "$png" "usr/share/icons/hicolor/$size/apps/$id.png"
done
put 644 packaging/copyright usr/share/doc/$name/copyright
install -d "$root/usr/share/man/man1"
gzip -9nc packaging/$name.1 > "$root/usr/share/man/man1/$name.1.gz"
printf '%s (%s) stable; urgency=low\n\n  * First release.\n\n -- Strata Files <strata-files@localhost>  %s\n' \
  "$name" "$version" "$(date -uR -d "@$SOURCE_DATE_EPOCH")" | gzip -9nc > "$root/usr/share/doc/$name/changelog.gz"

mkdir "$root/DEBIAN"
sed -e "s/@VERSION@/$version/" -e "s/@ARCH@/$arch/" \
  -e "s/@SIZE@/$(du -sk --apparent-size "$root/usr" | cut -f1)/" packaging/control.in > "$root/DEBIAN/control"
(cd "$root" && find usr -type f -print0 | sort -z | xargs -0 md5sum) > "$root/DEBIAN/md5sums"

mkdir -p dist
deb=dist/${name}_${version}_$arch.deb
dpkg-deb --root-owner-group -Zxz --build "$root" "$deb" > /dev/null
echo "$deb"
