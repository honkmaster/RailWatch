set shell := ["sh", "-eu", "-c"]

kindle_target := "armv7-unknown-linux-musleabihf"
kindle_volume := env_var_or_default("KINDLE_VOLUME", "/Volumes/Kindle")
kindle_linker := env_var_or_default("KINDLE_LINKER", "arm-linux-musleabihf-gcc")
rustup := env_var_or_default("RUSTUP", `command -v rustup || printf '%s' /opt/homebrew/opt/rustup/bin/rustup`)

default:
    @just --list

# Check that the Rust project builds on this computer.
build:
    cargo build

# Run the deterministic unit tests.
test:
    cargo test

# Format the Rust source.
format:
    cargo fmt

# Run Rust's linter.
lint:
    cargo clippy --all-targets

# Run the linter and tests without changing source files.
check: lint test

# Render a local dashboard preview with synthetic data.
preview:
    cargo run --release -- --preview

# Render the landscape dashboard preview.
preview-landscape:
    cargo run --release -- --preview --landscape

# Preview the NordWestBahn operator logo.
preview-nwb:
    cargo run --release -- --preview --nwb

# Query Transitous using the supplied config; makes real network requests.
probe config="config.example.json":
    cargo run --release -- --probe "{{config}}"

# Cross-compile the static ARM binary for the Paperwhite 2.
kindle-build:
    CC_armv7_unknown_linux_musleabihf="{{kindle_linker}}" \
    CARGO_TARGET_ARMV7_UNKNOWN_LINUX_MUSLEABIHF_LINKER="{{kindle_linker}}" \
    RUSTC="$("{{rustup}}" which --toolchain stable rustc)" \
    "{{rustup}}" run stable cargo build --locked --release --target "{{kindle_target}}"

# Experimental Kindle 4 non-touch: use the soft-float ABI with the ARM toolchain.
kindle4-build:
    CC_armv7_unknown_linux_musleabi="{{kindle_linker}}" \
    CFLAGS_armv7_unknown_linux_musleabi="-mfloat-abi=soft" \
    CARGO_TARGET_ARMV7_UNKNOWN_LINUX_MUSLEABI_LINKER="{{kindle_linker}}" \
    RUSTFLAGS="-C link-arg=-mfloat-abi=soft" \
    RUSTC="$("{{rustup}}" which --toolchain stable rustc)" \
    "{{rustup}}" run stable cargo build --locked --release --target armv7-unknown-linux-musleabi

# Deploy app files to a mounted Kindle; never overwrite its config or cache.
deploy: kindle-build
    @mount | grep -F ' on {{kindle_volume}} ' >/dev/null || { echo "Kindle volume is not mounted: {{kindle_volume}}" >&2; exit 1; }
    @test -d "{{kindle_volume}}/documents" && test -d "{{kindle_volume}}/extensions" || { echo "Kindle documents or extensions directory is missing" >&2; exit 1; }
    mkdir -p "{{kindle_volume}}/extensions/Railwatch"
    cp "target/{{kindle_target}}/release/railwatch-kindle" "{{kindle_volume}}/extensions/Railwatch/railwatch"
    cp kindle-extension/config.xml kindle-extension/menu.json kindle-extension/run.sh kindle-extension/stop.sh kindle-extension/supervisor.sh kindle-extension/restore-sleep.sh kindle-extension/recover-sleep.sh kindle-extension/restore-frontlight.sh kindle-extension/recover-frontlight.sh "{{kindle_volume}}/extensions/Railwatch/"
    cmp "target/{{kindle_target}}/release/railwatch-kindle" "{{kindle_volume}}/extensions/Railwatch/railwatch"
    @echo "Deployed. Eject the Kindle before disconnecting it."

# Explicitly replace the Kindle's location config with the private local file.
deploy-config:
    @mount | grep -F ' on {{kindle_volume}} ' >/dev/null || { echo "Kindle volume is not mounted: {{kindle_volume}}" >&2; exit 1; }
    @test -d "{{kindle_volume}}/documents" || { echo "Kindle documents directory is missing" >&2; exit 1; }
    @test -f config.local.json || { echo "Create config.local.json first" >&2; exit 1; }
    cp config.local.json "{{kindle_volume}}/documents/railwatch.json"
    @echo "Location config replaced on Kindle. Eject before disconnecting."
