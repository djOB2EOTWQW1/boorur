#!/usr/bin/env bash
set -euo pipefail

export PATH="$HOME/.local/boorur-ci/node/bin:$HOME/.cargo/bin:$PATH"
export RUSTUP_TOOLCHAIN="${RUST_VERSION:?Set RUST_VERSION}"

case "${1:-}" in
  prepare)
    if (( EUID == 0 )); then
      as_root=()
    else
      as_root=(sudo)
    fi

    if command -v pacman >/dev/null; then
      "${as_root[@]}" pacman -Syu --noconfirm --needed curl ca-certificates git base-devel \
        pkgconf gtk3 webkit2gtk-4.1 librsvg openssl libayatana-appindicator xz
    else
      "${as_root[@]}" apt-get update
      "${as_root[@]}" apt-get install -y --no-install-recommends \
        build-essential ca-certificates curl git pkg-config xz-utils libssl-dev \
        libgtk-3-dev libwebkit2gtk-4.1-dev librsvg2-dev libayatana-appindicator3-dev webp-pixbuf-loader
    fi

    if ! command -v rustup >/dev/null; then
      curl --fail --silent --show-error --location https://sh.rustup.rs | \
        sh -s -- -y --profile minimal --default-toolchain none
    fi
    rustup toolchain install "$RUSTUP_TOOLCHAIN" --profile minimal --component rustfmt,clippy

    tools=$(mktemp -d)
    trap 'rm -rf -- "$tools"' EXIT
    node_version=${NODE_VERSION:?Set NODE_VERSION}
    node_archive="node-v$node_version-linux-x64.tar.xz"
    node_url="https://nodejs.org/dist/v$node_version"
    (
      cd -- "$tools"
      curl --fail --silent --show-error --location --remote-name "$node_url/SHASUMS256.txt"
      curl --fail --silent --show-error --location --remote-name "$node_url/$node_archive"
      awk -v file="$node_archive" '$2 == file { print }' SHASUMS256.txt | sha256sum --check
      mkdir -p -- "$HOME/.local/boorur-ci/node"
      tar -xJf "$node_archive" --strip-components=1 -C "$HOME/.local/boorur-ci/node"
    )

    rustc --version
    node --version
    cargo fetch --locked
    npm --prefix booru-gui ci
    ;;
  check)
    if command -v pacman >/dev/null; then
      # GDK Pixbuf uses Glycin on CachyOS. Check that its nested sandbox can start.
      bwrap --unshare-user --unshare-net --ro-bind / / --proc /proc --dev /dev true
      # Pacman's hook cannot create its own network namespace in Docker.
      # The container is offline at this point, so rebuild the MIME cache here.
      update-mime-database /usr/share/mime
    fi

    cargo fmt --all --check
    cargo clippy --workspace --all-targets --offline --locked -- -D warnings
    cargo test --workspace --offline --locked
    cargo clippy --workspace --all-targets --offline --locked --features booru-cli/offline -- -D warnings
    cargo test --workspace --offline --locked --features booru-cli/offline

    cd booru-gui
    npm run format:check
    npm run check
    npm test
    npm run tauri build -- --no-bundle -- --offline --locked
    cd ..
    BOORU_ACCEPTANCE_CI_BINARY=target/release/booru-gui node --test .github/acceptance-artifact.test.mjs
    ;;
  *)
    printf 'Usage: %s prepare|check\n' "$0" >&2
    exit 2
    ;;
esac
