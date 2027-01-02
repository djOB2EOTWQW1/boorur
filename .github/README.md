<h1 align="center">Boorur</h1>

<p align="center">
  A desktop viewer for Danbooru, yande.re, and Gelbooru.<br>
  Search by tag, save originals, and browse your media library offline.
</p>

<p align="center">English · <a href="README-RU.md">Русский</a></p>

## Screenshots

<img width="2560" height="1396" alt="Boorur desktop interface" src="https://github.com/user-attachments/assets/1a12a16b-16bb-4878-9b56-c8ca0db300fb" />

## Features

- Tag search with autocomplete
- Artwork previews alongside search results
- Rating filters and a tag blacklist
- Private tabs and the option to restore regular tabs at startup
- Bookmark folders and previews without downloading the original
- One download queue across tabs, with retries for failed downloads
- A media library for finding files by name or tag, viewing images, and playing videos
- Themes and adjustable interface scale

## Media library

Open **Tools → Media library** or select **Media library** in **Downloads**. Type a filename or tag, or click a tag in the file details to find related downloads.

- Double-click a file to expand the viewer. Use the arrow buttons to browse and Esc to return to the list.
- Zoom with the mouse wheel and drag to pan. For videos, use the playback controls to pause, seek, or adjust the volume.
- Select **Find older downloads** to scan a folder and confirm matches with saved posts. If a file moved, select **Locate file** to link it again.

Regular downloads appear automatically. To include a download from a private tab, select **Add to library** in the download queue.

Right-click a file, or check several files and select **Manage files**. **Remove from library** keeps the files on disk. **Delete from disk** permanently deletes them after confirmation.

## Feedback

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
