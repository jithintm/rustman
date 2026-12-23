#!/bin/sh
# Puts the app you just built in Applications. A running copy keeps working and offers to restart.
set -e
new="$(dirname "$0")/../target/release/bundle/macos/Rustman.app"
app="${1:-/Applications/Rustman.app}"
codesign --verify --deep "$new"
next="$(dirname "$app")/.Rustman-next.app"
rm -rf "$next"
ditto "$new" "$next"
old="$(mktemp -d)"
[ ! -e "$app" ] || mv "$app" "$old/"
mv "$next" "$app" || { mv "$old/$(basename "$app")" "$app"; exit 1; }
rm -rf "$old"
echo "Installed. A running copy shows Update ready."
