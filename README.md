# Rustman

A local-first API client built entirely in Rust — inspired by Postman and [Ardia](https://ardia.dev), with a clean dark navy UI and seamless macOS integration.

![Rustman screenshot](assets/screenshot.png)

## Features

- **HTTP requests** — GET, POST, PUT, PATCH, DELETE, HEAD, OPTIONS
- **Auth** — Bearer token, Basic auth, API key (header or query param)
- **Request body** — raw JSON, raw text, form-urlencoded, none
- **Query params & headers** — key/value table with inline enable/disable
- **Environments** — named variable sets, interpolated into URLs and headers with `{{variable}}`
- **Collections** — group and save requests, with folder organisation
- **History** — every sent request logged automatically
- **Response viewer** — JSON syntax highlighting, status badge, timing, size
- **Code generation** — export any request as `curl`, Python `requests`, or JavaScript `fetch`
- **Tabs** — multiple open requests, vertical tab list in sidebar
- **100% offline** — no account, no cloud sync, no telemetry. Data never leaves your machine.

## Design

- Ardia-inspired layout: traffic lights and tabs live in the sidebar, zero title bar
- Dark navy / near-black palette with vivid orange accent
- Seamless macOS window (fullsize content view, no decorations strip)
- Material Design 3 UX principles — pill buttons, tonal containers, type hierarchy

## Built with

- [egui](https://github.com/emilk/egui) / [eframe](https://github.com/emilk/egui/tree/master/crates/eframe) 0.31 — immediate-mode GUI
- [reqwest](https://github.com/seanmonstar/reqwest) 0.13 — async HTTP (blocking feature, rustls)
- [serde](https://serde.rs) / [serde_json](https://github.com/serde-rs/json) — serialisation
- Rust edition 2024

## Building

```bash
git clone https://github.com/jithintm/rustman
cd rustman
cargo run
```

Requires Rust 1.80+. No external system dependencies.

## Roadmap

- [ ] Filesystem-backed collections (`.bru`-style plain files, git-friendly)
- [ ] Postman collection import
- [ ] `.env` file support
- [ ] Folder-level batch run
- [ ] WebSocket support
- [ ] Mock server
- [ ] OpenAPI import → auto-generate collection

## License

MIT
