<h1 align="center">Boorur - a viewer for booru sites</h1>

<p align="center">
  A desktop booru viewer built with Rust and Tauri 2.<br>
  Search by tags, browse posts, and download original files.
</p>

<p align="center">English · <a href="README-RU.md">Русский</a></p>

## Screenshots

<img width="2560" height="1396" alt="image" src="https://github.com/user-attachments/assets/1a12a16b-16bb-4878-9b56-c8ca0db300fb" />


## Features

- Tag autocomplete and side-by-side previews
- Rating filters and a tag blacklist
- Private tabs and session restore for regular tabs
- Bookmark folders, with no need to download the original artwork
- One download queue across tabs, with retries for failed downloads
- Built-in image viewer and playback for animations and videos
- Themes and adjustable interface scale

## Install

[Download Boorur](https://github.com/djOB2EOTWQW1/boorur/releases)

- **Windows x64** — run `boorur_0.1.9_x64-setup.exe`. The standalone EXE requires WebView2.
- **Ubuntu 24.04 / Debian 13** — `sudo apt install ./boorur_0.1.9_amd64.deb`
- **CachyOS** — `sudo pacman -U ./boorur-0.1.9-1-x86_64.pkg.tar.zst`
- **AppImage** — `chmod +x boorur_0.1.9_amd64.AppImage`, then `./boorur_0.1.9_amd64.AppImage`.
- **Linux `.tar.gz`** — extract the archive and run `./boorur`. See the README inside for dependencies.

Found a bug? [Open an issue](https://github.com/djOB2EOTWQW1/boorur/issues/new/choose) with your Boorur version, OS, and what you did.

## Build from source

On Linux, install Rust with Cargo, Node.js with npm, and the [Tauri 2 prerequisites for Linux](https://v2.tauri.app/start/prerequisites/#linux), including WebKitGTK 4.1.

Run these commands from the repository root to build a release binary without an installer.

```sh
cd booru-gui
npm ci
npm run tauri build -- --no-bundle
cd ..
```

Run Boorur from the repository root.

```sh
./target/release/booru-gui
```

The built-in video player uses `libmpv.so.2`. In regular tabs, you can also open videos in `mpv` if it’s installed.

## Development

Development uses the same [build prerequisites](#build-from-source). Run these commands from the repository root to start Boorur with Vite.

```sh
cd booru-gui
npm ci
npm run tauri dev
```

## Modular architecture

The core handles application logic. The `booru-api` and `booru-storage` crates implement the core’s interfaces for HTTP and storage. Core tests run without network access or a database.

| Module | Responsibility |
| --- | --- |
| [`booru-core`](../booru-core/) | Search, filtering, tab sessions, and the shared download queue |
| [`booru-api`](../booru-api/) | HTTP clients and adapters for booru sites |
| [`booru-storage`](../booru-storage/) | SQLite metadata, settings, disk cache, and downloaded files |
| [`booru-gui`](../booru-gui/) | Tauri 2 desktop application with Svelte 5 and TypeScript |
| [`booru-cli`](../booru-cli/) | Command-line and terminal interfaces for testing |

## Tests

Run the Rust tests and frontend checks from the repository root. By default, `cargo test` covers the core, API, storage, and CLI.

```sh
cargo test --locked
cd booru-gui
npm ci
npm run check
npm test
```

To test all Rust packages, including the GUI, run `cargo test --workspace --locked` from the repository root. On Linux, this requires the Tauri dependencies.

## License

[GNU General Public License v3.0](../LICENSE)
