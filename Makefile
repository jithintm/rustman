APP     = Rustman.app
BINARY  = target/release/rustman
VERSION = $(shell grep '^version' Cargo.toml | head -1 | cut -d'"' -f2)

.PHONY: run build bundle clean

run:
	cargo run

build:
	cargo build --release

bundle: build
	rm -rf $(APP)
	mkdir -p $(APP)/Contents/MacOS
	mkdir -p $(APP)/Contents/Resources
	cp $(BINARY) $(APP)/Contents/MacOS/rustman
	chmod +x $(APP)/Contents/MacOS/rustman
	@sed 's/__VERSION__/$(VERSION)/g' Info.plist.template > $(APP)/Contents/Info.plist
	@echo "Built $(APP)  (double-click to run)"

clean:
	cargo clean
	rm -rf $(APP)
