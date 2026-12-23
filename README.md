# Rustman

A local-first API client for macOS. HTTP, gRPC and WebSocket in one quiet window, with no account, no cloud and no telemetry. The look is inspired by the Arc browser and [Ardia](https://ardia.dev).

![Rustman with a filtered JSON response](assets/screenshot.png)

## Features

**Requests**
- HTTP with JSON, text, XML, form, multipart, GraphQL and binary bodies
- gRPC, unary and streaming, with schemas from server reflection or `.proto` files
- WebSocket and server-sent events, shown as they arrive
- Bearer, Basic, API key and OAuth 2.0 client credentials, inherited from the collection or folder
- Cookies, redirects, timeouts and TLS checks, set per request

**Responses**
- Filter JSON by ticking fields and adding conditions, or type a path such as `$.products[*].title`
- Tests without scripting, and values saved from a response into a variable
- Everything that was sent, headers included

**Workspace**
- Collections with folders, a collection runner, and a searchable history
- Environments with `{{variables}}` and masked secrets
- Import from cURL, Postman, OpenAPI and `.env`. Export to Postman.
- Code generation for cURL, Python, JavaScript, Go and Rust
- A command palette (`⌘K`) and tabs in the sidebar

**Themes**
- 22 built in, from gradients such as Aurora and Sunset to Catppuccin, Tokyo Night and Rosé Pine, each in light and dark
- A color wheel, sliders and pickers to make your own. Text always stays readable.

![The theme editor](assets/themes.png)

## Your data

Everything is stored in `~/Library/Application Support/rustman/state.json`, readable only by your user account. Data from version 0.1 is converted on first launch and the original is kept beside it.

Secrets are masked in the app, but they are **not encrypted** in that file. Exports leave out variables marked secret and credentials typed into the Auth tab or sign-in headers. Check URLs and bodies yourself before sharing an export.

The app only contacts the servers you send requests to, and GitHub to check for updates, which you can turn off in Settings.

## Installing

Download `Rustman-macos-universal.zip` from the [latest release](https://github.com/jithintm/rustman/releases/latest), unzip it and move Rustman to Applications. It needs macOS 13.3 or newer. The app is not notarized by Apple, so the first time macOS blocks it: open System Settings, then Privacy & Security, and choose Open Anyway.

Rustman checks for a new release when it starts. **Update and restart** downloads it, checks its signature and installs it.

The Linux package is built automatically and is untested. It does not update itself.

## Building

Needs macOS 13.3 or newer, [Rust](https://rustup.rs) and Node 24.

```bash
git clone https://github.com/jithintm/rustman
cd rustman
make run      # development, with its own data folder
make build    # target/release/bundle/macos/Rustman.app
make install  # builds, then copies it to /Applications
make test     # interface and engine tests
```

| Folder | What it holds |
|---|---|
| `crates/engine` | Requests, imports, code generation and storage, in plain Rust |
| `src-tauri` | The [Tauri](https://tauri.app) shell: window, menu and commands |
| `ui` | The React interface, built with [uiarc](https://uiarc.dev) components |

### Publishing a release

Raise the version in `src-tauri/tauri.conf.json`, `src-tauri/Cargo.toml` and `crates/engine/Cargo.toml`, commit, then push a tag such as `v0.2.1`. GitHub builds, signs and publishes it. Signing uses the `TAURI_SIGNING_PRIVATE_KEY` repository secret.

## Roadmap

- [ ] Collections as plain files that work well with Git
- [ ] Scripts before and after a request
- [ ] Mock server
- [ ] OAuth 2.0 for gRPC

## License

MIT. The uiarc components keep their own MIT license in `ui/components/arc/LICENSE`.
