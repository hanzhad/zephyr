# Raspberry Pi 3B+ Device Build & Packaging

This directory holds the systemd unit and release packaging script for Raspberry Pi 3B+.

## Cross-Compilation Targets

Supported Cargo targets in `core/.cargo/config.toml`:

- `aarch64-unknown-linux-gnu` (64-bit Raspberry Pi OS Lite, recommended)
- `armv7-unknown-linux-gnueabihf` (32-bit Raspberry Pi OS Lite)

Install the cross-linker and point `pkg-config` at your target sysroot before building:

```bash
export PKG_CONFIG_ALLOW_CROSS=1
export PKG_CONFIG_SYSROOT_DIR=/opt/sysroot/pi3b-arm64
export PKG_CONFIG_PATH="${PKG_CONFIG_SYSROOT_DIR}/usr/lib/aarch64-linux-gnu/pkgconfig"

cargo build --manifest-path core/Cargo.toml --release --target aarch64-unknown-linux-gnu -p tvos-core
```

For 32-bit ARMv7 builds, set the sysroot path and run:

```bash
cargo build --manifest-path core/Cargo.toml --release --target armv7-unknown-linux-gnueabihf -p tvos-core
```

## Packaging a Deployment Bundle

Build the client bundles first, then run `device/package-bundle.sh`:

```bash
./device/package-bundle.sh aarch64-unknown-linux-gnu
```

The script packs `tvos-core`, `client/apps/tv-shell/dist/tv-shell.js`, `client/apps/phone-remote/dist`, and `device/tvos-core.service` into `dist/zephyr-<target>.tar.gz`.

## Installing on the Device

Extract the archive into `/opt/zephyr` and install the systemd unit:

```bash
sudo tar -xzf zephyr-aarch64-unknown-linux-gnu.tar.gz -C /opt
sudo install -m 0644 /opt/zephyr/tvos-core.service /etc/systemd/system/tvos-core.service
sudo systemctl daemon-reload
sudo systemctl enable --now tvos-core.service
```
