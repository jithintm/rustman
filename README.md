<img src="ui/icons/yonder-night.svg" width="96" alt="" />

# Yonder

A local-first API client for macOS. HTTP, gRPC and WebSocket in one quiet window, with no account, no cloud and no telemetry. The look is inspired by the Arc browser and [Ardia](https://ardia.dev). It was called Rustman until version 0.2.1.

![Yonder with a request and its response side by side](assets/screenshot.png)

## Features

**Requests**
- HTTP with JSON, text, XML, form, multipart, GraphQL and binary bodies
- gRPC, unary and streaming, with schemas from server reflection or `.proto` files
- WebSocket and server-sent events, shown as they arrive
- Bearer, Basic, API key and OAuth 2.0 client credentials, inherited from the collection or folder
- Cookies, redirects, timeouts and TLS checks, set per request

**Responses**
- Filter JSON by ticking fields and adding conditions, or type a path such as `$.products[*].title`
- Open any list as a table in its own tab: sort, filter, search, hide and resize columns, select cells to total them
- Save a table as Excel or CSV, or copy it for Excel, Google Sheets, Markdown or JSON
- See what changed since the previous response, or since one you kept
- Save a response with its request, and open both again from History
- Tests without scripting, and values saved from a response into a variable
- Everything that was sent, headers included

![A response opened as a table](assets/table.png)

**Workspace**
- Collections with folders, a collection runner, and a searchable history
- Environments with `{{variables}}` and masked secrets
- The side you are using gets more room, and query parameters stay in step with the URL
- Import from cURL, Postman, OpenAPI and `.env`, or drop the file on the window. Export to Postman.
- Code generation for cURL, Python, JavaScript, Go and Rust
- A command palette (`⌘K`) and tabs in the sidebar

**Themes**
- 22 built in, from gradients such as Aurora and Sunset to Catppuccin, Tokyo Night and Rosé Pine, each in light and dark
- A color wheel, sliders and pickers to make your own. Text always stays readable.
- Two app icons, Night and Dawn

![The theme editor](assets/themes.png)

## Your data

Everything is stored in `~/Library/Application Support/rustman/state.json`, readable only by your user account. Responses you save are in the `responses` folder beside it, without the credentials the request was sent with. Data from version 0.1 is converted on first launch and the original is kept beside it.

Secrets are masked in the app, but they are **not encrypted** in that file. Exports leave out variables marked secret and credentials typed into the Auth tab or sign-in headers. Check URLs and bodies yourself before sharing an export.

The app only contacts the servers you send requests to, and GitHub to check for updates, which you can turn off in Settings.

## Installing

Paste this in Terminal. It installs the latest version, and running it again updates the one you have:

```sh
curl -fsSL https://raw.githubusercontent.com/jithintm/yonder/main/install.sh | sh
```

Or download `Yonder-macos-universal.zip` from the [latest release](https://github.com/jithintm/yonder/releases/latest), unzip it and move Yonder to Applications. It needs macOS 13.3 or newer. The app is not notarized by Apple, so the first time macOS blocks it: open System Settings, then Privacy & Security, and choose Open Anyway.

Yonder looks for a new release when it starts and every six hours. It downloads it, checks its signature and installs it while you work, then shows **Update ready** in the sidebar. **Restart** brings your tabs back in the new version. You can turn this off in Settings.

The Linux package is built automatically and is untested. It does not update itself.

## Building

Needs macOS 13.3 or newer, [Rust](https://rustup.rs) and Node 24.

```bash
git clone https://github.com/jithintm/yonder
cd yonder
make run      # development, with its own data folder
make build    # target/release/bundle/macos/Yonder.app
make install  # builds, then puts it in Applications. An open copy keeps running
make test     # interface and engine tests
```

| Folder | What it holds |
|---|---|
| `crates/engine` | Requests, imports, code generation and storage, in plain Rust |
| `crates/cli` | The mock server, `yonder-cli` |
| `src-tauri` | The [Tauri](https://tauri.app) shell: window, menu and commands |
| `ui` | The React interface, built with [uiarc](https://uiarc.dev) components |

### Publishing a release

Raise the version in `src-tauri/tauri.conf.json`, `package.json` and the three `Cargo.toml` files under `src-tauri` and `crates`, commit, then push a tag such as `v0.2.1`. GitHub builds, signs and publishes it. Signing uses the `TAURI_SIGNING_PRIVATE_KEY` repository secret.

## Mock server

`yonder-cli` serves an API from its description: OpenAPI 3, Swagger 2, Postman or Yonder collections, and `.proto` files.

Install it on macOS, in `~/.local/bin`:

```sh
curl -fsSL https://raw.githubusercontent.com/jithintm/yonder/main/install.sh | sh -s -- --cli
```

Or build it:

```sh
cargo build --release -p yonder-cli

# HTTP from OpenAPI, on http://127.0.0.1:4010
target/release/yonder-cli mock openapi.yaml
curl -H 'Prefer: code=404' http://127.0.0.1:4010/pets/7

# gRPC from .proto files, over plaintext HTTP/2, with server reflection
target/release/yonder-cli mock greeter.proto --port 50051
```

With AI agents, use `--port 0 --json` for one JSON object per line, and read what was sent from `GET /__yonder/requests`.

## Roadmap

- [ ] Collections as plain files that work well with Git
- [ ] Scripts before and after a request
- [x] Mock server
- [ ] OAuth 2.0 for gRPC

## License

MIT. The uiarc components keep their own MIT license in `ui/components/arc/LICENSE`.
