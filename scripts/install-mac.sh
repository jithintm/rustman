#!/bin/sh
# Puts the app you just built in Applications. A running copy keeps working and offers to restart.
set -e
new="$(dirname "$0")/../target/release/bundle/macos/Yonder.app"
app="${1:-/Applications/Yonder.app}"
# A copy still called Rustman is replaced where it is, and takes the new name when it opens.
if [ -z "$1" ] && [ ! -e "$app" ] && [ -e /Applications/Rustman.app ]; then app=/Applications/Rustman.app; fi
codesign --verify --deep "$new"
next="$(dirname "$app")/.Yonder-next.app"
rm -rf "$next"
ditto "$new" "$next"
old="$(mktemp -d)"
[ ! -e "$app" ] || mv "$app" "$old/"
mv "$next" "$app" || { mv "$old/$(basename "$app")" "$app"; exit 1; }
rm -rf "$old"
echo "Installed. A running copy shows Update ready."
