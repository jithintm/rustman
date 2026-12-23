.PHONY: run build test install clean

run: node_modules
	RUSTMAN_DATA_DIR=$(CURDIR)/target/dev-data npx tauri dev

build: node_modules
	npx tauri build

test: node_modules
	npm test

install: build
	scripts/install-mac.sh

clean:
	cargo clean
	rm -rf dist node_modules

node_modules: package-lock.json
	npm ci && touch node_modules
