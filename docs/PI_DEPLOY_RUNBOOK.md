# Raspberry Pi 3B+ Deploy Runbook

**Status:** Approved for Implementation (`READY_FOR_OWNER`)
**Target Host:** `media@192.168.1.14` (Raspberry Pi 3B+, `aarch64` / `arm64`)
**Phone Remote URL:** `http://192.168.1.14:8080`
**Companion Spec:** [ARCHITECTURE_V2.md](./ARCHITECTURE_V2.md) | [HARDWARE_ACCEPTANCE.md](./HARDWARE_ACCEPTANCE.md)

---

## 1. Hard Safety Invariants (Preserve `media-stick` / Kodi OS)

The target Raspberry Pi runs `media-stick` / Kodi OS. Every deploy and test session MUST remain 100% reversible.

- **Use reversible `systemctl stop` only** when pausing the stock service for a Zephyr test run.
- **NEVER** run `systemctl disable` on stock services.
- **NEVER** run `apt remove` or `apt upgrade`.
- **NEVER** modify `/boot/firmware/*`.
- **NEVER** modify `/etc/media-stick/*`.
- **NEVER** modify `/opt/media-stick/*`.
- **NEVER** run `systemctl enable tvos-core.service` (keep Zephyr manual/reversible until owner explicitly authorizes autostart).

If any step requires violating these invariants, stop immediately and ask the owner.

---

## 2. Cached `arm64` Docker Cross-Build

Use the pre-cached cross-compilation builder image to produce a release binary for `aarch64-unknown-linux-gnu` (~25 s incremental release build):

- **Builder image:** `zephyr-arm64-builder:latest`
- **Target triple:** `aarch64-unknown-linux-gnu`
- **Build profile:** `--release`

Verify the builder image exists before building:
```bash
docker image inspect zephyr-arm64-builder:latest >/dev/null
```

Run the cross-build using the cached cargo registry and target volumes:
```bash
docker run --rm \
  -v "$PWD":/work \
  -v zephyr-cargo-registry:/usr/local/cargo/registry \
  -v zephyr-cargo-target:/work/target \
  -w /work \
  zephyr-arm64-builder:latest \
  cargo build --release --target aarch64-unknown-linux-gnu
```

Confirm the output binary is an `aarch64` ELF executable before copying it to the Pi:
```bash
file target/aarch64-unknown-linux-gnu/release/app
```

---

## 3. Reversible Deploy Procedure (`media@192.168.1.14`)

1. **Snapshot current state** on the Pi (do not touch `/boot/firmware/*`, `/etc/media-stick/*`, or `/opt/media-stick/*`):
   ```bash
   ssh media@192.168.1.14 "systemctl is-active kodi media-stick 2>/dev/null || true"
   ```

2. **Ensure the user-owned staging directory exists and upload the new release binary** (preserving the previous binary for instant rollback):
   ```bash
   ssh media@192.168.1.14 "mkdir -p /home/media/zephyr"
   scp target/aarch64-unknown-linux-gnu/release/app media@192.168.1.14:/home/media/zephyr/app.new
   ```

3. **Swap the staged binary atomically** inside the user-owned directory:
   ```bash
   ssh media@192.168.1.14 "
     [ -f /home/media/zephyr/app ] && cp -f /home/media/zephyr/app /home/media/zephyr/app.prev || true &&
     mv -f /home/media/zephyr/app.new /home/media/zephyr/app &&
     chmod +x /home/media/zephyr/app
   "
   ```

4. **Pause stock media service reversibly** (ONLY `systemctl stop`, NEVER `disable`):
   ```bash
   ssh media@192.168.1.14 "sudo systemctl stop media-stick"
   ```

5. **Start or restart Zephyr** (manual/transient run under the headless `zephyr` user so redeploys load the new binary; do NOT run `systemctl enable tvos-core.service`):
   ```bash
   ssh media@192.168.1.14 "sudo systemctl restart tvos-core.service"
   ```

6. **Verify service health and Phone Remote reachability:**
   - Health endpoint: `curl -sf http://192.168.1.14:8080/health`
   - Phone Remote UI: `http://192.168.1.14:8080`
   - Note: `/health` alone does **not** prove HDMI scanout or audio works. Complete [HARDWARE_ACCEPTANCE.md](./HARDWARE_ACCEPTANCE.md) after every deploy.

---

## 4. Instant Rollback Procedure

To restore the previous Zephyr binary:
```bash
ssh media@192.168.1.14 "
  sudo systemctl stop tvos-core.service &&
  [ -f /home/media/zephyr/app.prev ] && mv -f /home/media/zephyr/app.prev /home/media/zephyr/app &&
  sudo systemctl start tvos-core.service
"
```

To restore the stock `media-stick` / Kodi OS cleanly:
```bash
ssh media@192.168.1.14 "
  sudo systemctl stop tvos-core.service &&
  sudo systemctl start media-stick
"
```

---

## 5. Secret & Token Hygiene

- **NEVER** commit raw API tokens, access tokens, refresh tokens, passwords, cookies, or signed playback URLs to git.
- **NEVER** print raw credentials or signed URLs in terminal output, deploy logs, screenshots, or documentation.
- Keep provider secrets inside the encrypted vault (`vault-encfs` with a `0600` keyfile in Wave 1; `vault-ram` in Wave 2).
- Scrub any temporary staging credentials or one-off env files from `/tmp` and `/home/media/zephyr/` immediately after verification completes:
  ```bash
  ssh media@192.168.1.14 "rm -f /tmp/zephyr-*.env /tmp/zephyr-*.token /home/media/zephyr/*.tmp"
  ```
- Confirm `player-mpv` log output passes `MPV_EVENT_LOG_MESSAGE` redaction (`token=`, `sig=`, `key=`, `auth=`, `Authorization`, `Cookie`, query strings stripped).
