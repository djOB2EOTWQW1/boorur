<h1 align="center">Boorur - a viewer for booru sites</h1>

<p align="center">
  A desktop booru viewer built with Rust and Tauri 2.<br>
  Search by tags, browse posts, and download original files.
</p>

Modular architecture
--------------------

Boorur separates application logic from networking and storage:

- **`booru-core`** defines the application logic and the interfaces it needs. It does not depend on the HTTP client, SQLite, or the user interface.
- **`booru-api`** implements the interfaces for communicating with booru sites over HTTP.
- **`booru-storage`** handles caching, local files, and SQLite persistence.

The API and storage modules depend on the core, not the other way around. This lets the core be tested without talking to live booru sites or opening a real database.
