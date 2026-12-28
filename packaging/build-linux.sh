#!/usr/bin/env bash
set -euo pipefail

case "${1:-}" in
  deb|pacman|appimage) bundle=$1 ;;
  *) printf 'Usage: %s deb|pacman|appimage\n' "$0" >&2; exit 2 ;;
esac

if [[ $(uname -s) != Linux || $(uname -m) != x86_64 ]]; then
  printf 'This script builds Linux x86_64 packages.\n' >&2
  exit 2
fi

repo=$(cd -- "$(dirname -- "$0")/.." && pwd -P)
target="$repo/target"
output="$target/linux-packages/$bundle"
mkdir -p -- "$output"
exec 9>"$target/.build-linux.lock"
flock 9
work=$(mktemp -d -- "$output/.build.XXXXXXXX")
trap 'rm -rf -- "$work"' EXIT

export CARGO_TARGET_DIR="$target"
export TMPDIR="$work"
export XDG_CACHE_HOME="$target/xdg-cache"
export npm_config_cache="$target/npm-cache"
cd -- "$repo/booru-gui"
version=$(node -p 'require("./package.json").version')
bundle_options=()
if [[ $bundle == appimage ]]; then
  export APPIMAGE_EXTRACT_AND_RUN=1
  gst_source=${GSTREAMER_PLUGINS_DIR:-/usr/lib/$(uname -m)-linux-gnu/gstreamer-1.0}
  if [[ ! -d $gst_source && -z ${GSTREAMER_PLUGINS_DIR:-} ]]; then
    gst_source=/usr/lib/gstreamer-1.0
  fi
  # WebKitGTK needs appsink. Keep codec plugins out of the bundle so their
  # dependencies do not shadow the libraries used by the system libmpv.
  export GSTREAMER_PLUGINS_DIR="$work/gst-plugins"
  install -d "$GSTREAMER_PLUGINS_DIR"
  install -m644 "$gst_source"/{libgstapp,libgstcoreelements,libgsttypefindfunctions}.so \
    "$GSTREAMER_PLUGINS_DIR/"
else
  bundle_options+=(--no-binary-patching)
fi
npm run tauri build -- --ci --no-sign "${bundle_options[@]}" \
  --config src-tauri/release-linux.json --bundles "$bundle" -- --locked

case "$bundle" in
  appimage)
    package="boorur_${version}_amd64.AppImage"
    install -m755 "$target/release/bundle/appimage/$package" "$work/$package"
    files=("$package")
    ;;
  deb)
    package="boorur_${version}_amd64.deb"
    cp -- "$target/release/bundle/deb/$package" "$work/"
    archive="boorur_${version}_linux_x86_64"
    install -Dm755 "$target/release/boorur" "$work/$archive/boorur"
    install -Dm644 "$repo/LICENSE" "$work/$archive/LICENSE"
    install -Dm644 "$repo/packaging/tarball-readme.txt" "$work/$archive/README.txt"
    cp -R -- "$repo/booru-gui/public/licenses" "$work/$archive/licenses"
    (cd -- "$work" && tar -czf "$archive.tar.gz" "$archive")
    files=("$package" "$archive.tar.gz")
    ;;
  pacman)
    cp -- "$target/release/bundle/pacman/PKGBUILD" "$work/"
    source_archive="boorur_${version}_x86_64.tar.gz"
    cp --reflink=auto -- "$target/release/bundle/pacman/$source_archive" "$work/"
    (
      cd -- "$work"
      PKGDEST=$work SRCDEST=$work BUILDDIR=$work makepkg --clean --noconfirm
      makepkg --printsrcinfo > .SRCINFO
    )
    files=("boorur-$version-1-x86_64.pkg.tar.zst" PKGBUILD .SRCINFO "$source_archive")
    ;;
esac

(cd -- "$work" && sha256sum -- "${files[@]}" > SHA256SUMS)
for file in "${files[@]}" SHA256SUMS; do
  mv -f -- "$work/$file" "$output/$file"
done
printf 'Packages: %s\n' "$output"
