# Raspberry Pi 3B+ Device Build, Deploy & Packaging

This directory holds the one-command deploy script, systemd unit, helper scripts, and bundle packager for Raspberry Pi 3B+.

## One-Command Deploy & Verification

Run `device/deploy-pi.sh` from the repository root to build client bundles, sync artifacts to the Pi, install `tvos-core`, restart `tvos-core.service`, and verify `/health`.

### First-Time Provision + Native Build on Pi 3B+

```bash
./device/deploy-pi.sh --host pi@192.168.1.50 --provision
```

### Subsequent Deploys or Optional Overrides

```bash
# Preview every planned command offline without SSH
./device/deploy-pi.sh --host pi@192.168.1.50 --dry-run

# Deploy a prebuilt cross-compiled binary with a LAN PIN and custom DRM card
./device/deploy-pi.sh \
  --host pi@192.168.1.50 \
  --mode cross \
  --pin 4829 \
  --drm-device /dev/dri/card1
```

Supported flags:

- `--host <user@pi-ip>` (required): SSH target for the Raspberry Pi.
- `--mode native-pi|cross` (default `native-pi`): compiles `tvos-core` on the Pi (`native-pi`) or syncs `core/target/<target>/release/tvos-core` (`cross`).
- `--provision`: runs `provisioning/pi3b-setup.sh` on the Pi before installation.
- `--pin <4-8 digits>`: writes `/etc/systemd/system/tvos-core.service.d/10-lan-pin.conf` with `ZEPHYR_LAN_PIN`.
- `--drm-device <path>` (default `/dev/dri/card0`): sets the `--drm` path in `tvos-core.service`.
- `--dry-run`: prints planned steps without executing builds, `rsync`, `ssh`, or `curl`.

The script installs `/opt/zephyr/tvos-core`, `/opt/zephyr/tv-shell.js`, `/opt/zephyr/phone-remote/`, `/opt/zephyr/wifi-fallback.sh`, `/opt/zephyr/ota-update.sh`, `/etc/sudoers.d/zephyr-tvos`, and `/etc/systemd/system/tvos-core.service`, then checks `curl -sf http://<pi-ip>:8080/health`.

## Widevine CDM Placement (`libwidevinecdm.so`)

`tvos-player` loads Widevine CENC from `/usr/lib/chromium-browser/libwidevinecdm.so` by default.

Install the Raspberry Pi OS Widevine package or place an ARM-compatible `libwidevinecdm.so` at that path:

```bash
sudo apt-get update && sudo apt-get install -y libwidevinecdm0
ls -l /usr/lib/chromium-browser/libwidevinecdm.so
```

## Cross-Compilation Targets

Supported Cargo targets in `core/.cargo/config.toml`:

- `aarch64-unknown-linux-gnu` (64-bit Raspberry Pi OS Lite, recommended)
- `armv7-unknown-linux-gnueabihf` (32-bit Raspberry Pi OS Lite)

Set the target sysroot before building:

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

## Troubleshooting

Stream live daemon logs on the Pi:

```bash
ssh pi@192.168.1.50 'sudo journalctl -u tvos-core -f'
```

Verify service state, HTTP health, and DRM device nodes:

```bash
ssh pi@192.168.1.50 'systemctl status tvos-core.service --no-pager'
curl -sf http://192.168.1.50:8080/health
ssh pi@192.168.1.50 'ls -l /dev/dri/card*'
```
