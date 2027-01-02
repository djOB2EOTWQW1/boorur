<h1 align="center">Boorur</h1>

<p align="center">
  A desktop viewer for Danbooru, yande.re, and Gelbooru.<br>
  Search by tag, save originals, and browse your media library offline.
</p>

<p align="center"><a href=".github/README.md">English</a> · <a href=".github/README-RU.md">Русский</a></p>

## Media library

Open **Tools → Media library** to find downloads by filename or tag. You can zoom in on images, play videos, and switch between files without leaving the library.

## Modular architecture

- [`booru-core`](booru-core/) handles search, filtering, tabs, and the download queue.
- [`booru-api`](booru-api/) connects to booru sites over HTTP.
- [`booru-storage`](booru-storage/) manages SQLite metadata, cached data, and local files.
- [`booru-gui`](booru-gui/) provides the desktop interface built with Tauri and Svelte.
- [`booru-cli`](booru-cli/) provides terminal tools for testing.

The core defines the interfaces for networking and storage, so its tests can run offline without a database.
