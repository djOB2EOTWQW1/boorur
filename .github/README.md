<h1 align="center">Boorur</h1>

<p align="center">
  A desktop viewer for Danbooru, yande.re, and Gelbooru.<br>
  Search by tag, save originals, and browse your media library offline.
</p>

<p align="center">English · <a href="README-RU.md">Русский</a></p>

## Screenshots

<img width="2560" height="1396" alt="Boorur desktop interface" src="https://github.com/user-attachments/assets/1a12a16b-16bb-4878-9b56-c8ca0db300fb" />

## Features

- Tag autocomplete and side-by-side previews
- Rating filters and a tag blacklist
- Private tabs and session restore for regular tabs
- Bookmark folders and previews without downloading the original
- One download queue across tabs, with retries for failed downloads
- Offline search by filename or tag, with a built-in image and video viewer
- Themes and adjustable interface scale

## Media library

Open **Tools → Media library** or select **Media library** in **Downloads**. Type a filename or tag, or click a tag in the file details to find related downloads.

- Double-click a file to expand the viewer. Use the arrow buttons to browse and Esc to return to the list.
- Zoom with the mouse wheel and drag to pan. For videos, use the playback controls to pause, seek, or adjust the volume.
- Select **Find older downloads** to scan a folder and confirm matches with saved posts. If a file moved, select **Locate file** to link it again.

Regular downloads appear automatically. To include a download from a private tab, select **Add to library** in the download queue.

## Platform support

Linux and Windows support search, thumbnails, the post preview panel, bookmarks, and downloads.

| Feature | Linux | Windows x64 |
|---|---|---|
| Images and videos in the local media library | Built-in playback with `libmpv` | Built-in playback with WebView2 for supported codecs |
| Full image viewer for online posts in the main window or a separate window | Available | Unavailable |
| Native animation and video playback for online posts | Available. Built-in video requires `libmpv` | Unavailable |
| External video player | `/usr/bin/mpv`, launched explicitly in regular tabs | Unavailable |
| Open a saved file from a completed download | Available through `gio` | Available through the system file association for verified local files |
| Open application folders and links from Boorur | Available through `gio` | Available through File Explorer and the default browser |
| Copy post fields from the image menu | Available | Available |
| Unload idle tabs | Available | Available |
| Unload tabs using a memory limit | Uses PSS | Uses the private working set of Boorur and its WebView2 process group |

Boorur uses WebKitGTK on Linux and WebView2 on Windows. The installer can install WebView2. The standalone EXE requires it to be installed already. Restart Boorur after installing a Linux player or library to refresh playback availability.

On Windows, the memory limit requires the private working set counter and WebView2 process enumeration. Settings explains when these measurements are unavailable. Idle tab unloading works independently of either measurement.

## Install

[Download Boorur](https://github.com/djOB2EOTWQW1/boorur/releases)

Choose the package for your system. Run the Linux commands in a folder containing just the downloaded package.

- **Windows x64** — run the installer ending in `_x64-setup.exe`.
- **Ubuntu or Debian** — run `sudo apt install ./boorur_*_amd64.deb`.
- **CachyOS** — run `sudo pacman -U ./boorur-*-x86_64.pkg.tar.zst`.
- **AppImage** — run `chmod +x ./boorur_*_amd64.AppImage`, then `./boorur_*_amd64.AppImage`.
- **Linux archive** — extract the `.tar.gz` file and run `./boorur`. See the included README for dependencies.

Found a bug? [Open an issue](https://github.com/djOB2EOTWQW1/boorur/issues/new/choose) with your operating system and steps to reproduce it.

## Build from source

On Linux, install Rust with Cargo, Node.js with npm, and the [Tauri prerequisites for Linux](https://v2.tauri.app/start/prerequisites/#linux), including WebKitGTK.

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
| [`booru-gui`](../booru-gui/) | Tauri desktop application with Svelte and TypeScript |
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

[GNU General Public License](../LICENSE)
