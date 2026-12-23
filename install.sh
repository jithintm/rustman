#!/bin/sh
# Installs the latest Yonder, or updates the one you have. Your data is not touched.
#   curl -fsSL https://raw.githubusercontent.com/jithintm/yonder/main/install.sh | sh
#   curl -fsSL https://raw.githubusercontent.com/jithintm/yonder/main/install.sh | sh -s -- --cli
# --cli installs the mock server, yonder-cli, instead of the app.
# YONDER_DIR chooses another folder.
set -eu

fail() { echo "Yonder was not installed: $1" >&2; exit 1; }

get() { # file name on the release, folder to unpack into
  curl -fL --retry 3 --connect-timeout 15 --progress-bar -o "$tmp/$1" "https://github.com/jithintm/yonder/releases/latest/download/$1" || fail "the download did not finish. Check your connection and try again."
  mkdir "$2"
  ditto -x -k "$tmp/$1" "$2" || fail "the download is damaged. Try again."
}

install_cli() {
  dir="${YONDER_DIR:-$HOME/.local/bin}"
  echo "Downloading the latest yonder-cli"
  get yonder-cli-macos-universal.zip "$tmp/cli"
  chmod +x "$tmp/cli/yonder-cli"
  "$tmp/cli/yonder-cli" --help >/dev/null || fail "yonder-cli does not run on this Mac."
  mkdir -p "$dir" && cp "$tmp/cli/yonder-cli" "$dir/.yonder-cli-next" && mv -f "$dir/.yonder-cli-next" "$dir/yonder-cli" || fail "$dir cannot be written to."
  echo "Installed $dir/yonder-cli"
  case ":$PATH:" in *":$dir:"*) ;; *) echo "Add $dir to your PATH to run it by name." ;; esac
}

install_app() {
  major="$(sw_vers -productVersion | cut -d. -f1)" minor="$(sw_vers -productVersion | cut -d. -f2)"
  [ "$major" -gt 13 ] || { [ "$major" -eq 13 ] && [ "${minor:-0}" -ge 3 ]; } || fail "it needs macOS 13.3 or newer."

  dir="${YONDER_DIR:-/Applications}"
  if [ -z "${YONDER_DIR:-}" ] && [ ! -w "$dir" ]; then dir="$HOME/Applications"; fi
  mkdir -p "$dir" || fail "$dir cannot be written to."
  app="$dir/Yonder.app"
  # A copy from when it was called Rustman is replaced where it is, and takes the new name when it opens.
  if [ ! -e "$app" ] && [ -e "$dir/Rustman.app" ]; then app="$dir/Rustman.app"; fi

  echo "Downloading the latest Yonder"
  get Yonder-macos-universal.zip "$tmp/app"
  new="$tmp/app/Yonder.app"
  codesign --verify --deep --strict "$new" 2>/dev/null || fail "the download is damaged. Try again."
  version="$(plutil -extract CFBundleShortVersionString raw "$new/Contents/Info.plist")"

  # Copied beside the old app first, so the swap itself is two quick renames.
  next="$dir/.Yonder-next.app"
  rm -rf "$next"
  ditto "$new" "$next" || { rm -rf "$next"; fail "it could not be copied to $dir."; }
  if [ -e "$app" ]; then mv "$app" "$tmp/old.app" || { rm -rf "$next"; fail "the old copy in $dir could not be replaced."; }; fi
  if ! mv "$next" "$app"; then
    [ ! -e "$tmp/old.app" ] || mv "$tmp/old.app" "$app"
    fail "it could not be moved into $dir."
  fi

  echo "Installed Yonder $version in $dir"
  if pgrep -f "$app/Contents/MacOS/" >/dev/null; then echo "Yonder is open. Choose Restart next to Update ready in its sidebar, or reopen it."
  else echo "Open it with: open \"$app\""; fi
}

# Everything runs from here, so a download cut short runs nothing.
main() {
  [ "$(uname -s)" = Darwin ] || fail "this script is for macOS. For Linux, see https://github.com/jithintm/yonder/releases/latest"
  tmp="$(mktemp -d)"
  trap 'rm -rf "$tmp"' EXIT
  trap 'exit 1' INT TERM
  case "${1:-}" in
    "") install_app ;;
    --cli) install_cli ;;
    *) fail "unknown option $1. Use --cli, or nothing." ;;
  esac
}
main "$@"
