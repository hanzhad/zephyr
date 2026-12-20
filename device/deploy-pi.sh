#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
HOST=""
MODE="native-pi"
TARGET="${CARGO_TARGET:-aarch64-unknown-linux-gnu}"
PROVISION=0
PIN=""
DRM_DEVICE="/dev/dri/card0"
DRY_RUN=0
REMOTE_STAGE="/tmp/zephyr-deploy"

usage() {
  cat <<'EOF'
Usage: device/deploy-pi.sh --host <user@pi-ip> [options]

Build, sync, provision, install, and verify Zephyr on a Raspberry Pi 3B+.

Options:
  --host <user@pi-ip>      Target Raspberry Pi SSH destination (required)
  --mode <native-pi|cross> Build mode (default: native-pi)
  --target <triple>        Cross-compile Cargo target (default: aarch64-unknown-linux-gnu)
  --provision              Run provisioning/pi3b-setup.sh on the Pi before install
  --pin <4-8 digits>       Configure optional ZEPHYR_LAN_PIN systemd drop-in
  --drm-device <path>      DRM device path for tvos-core (default: /dev/dri/card0)
  --dry-run                Print planned commands without running builds or SSH
  -h, --help               Show this help text and exit
EOF
}

die() {
  echo "Error: $*" >&2
  exit 2
}

run_step() {
  if [[ "${DRY_RUN}" -eq 1 ]]; then
    printf '[dry-run] %s\n' "$*"
  else
    printf '==> %s\n' "$*"
    eval "$@"
  fi
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --host)
      [[ $# -ge 2 ]] || die "--host requires a value"
      HOST="$2"
      shift 2
      ;;
    --mode)
      [[ $# -ge 2 ]] || die "--mode requires a value"
      MODE="$2"
      shift 2
      ;;
    --target)
      [[ $# -ge 2 ]] || die "--target requires a value"
      TARGET="$2"
      shift 2
      ;;
    --provision)
      PROVISION=1
      shift
      ;;
    --pin)
      [[ $# -ge 2 ]] || die "--pin requires a value"
      PIN="$2"
      shift 2
      ;;
    --drm-device)
      [[ $# -ge 2 ]] || die "--drm-device requires a value"
      DRM_DEVICE="$2"
      shift 2
      ;;
    --dry-run)
      DRY_RUN=1
      shift
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      die "Unknown option: $1 (use --help for usage)"
      ;;
  esac
done

[[ -n "${HOST}" ]] || die "Missing required --host <user@pi-ip>"
if [[ "${MODE}" != "native-pi" && "${MODE}" != "cross" ]]; then
  die "Invalid --mode '${MODE}': expected native-pi or cross"
fi
if [[ -n "${PIN}" && ! "${PIN}" =~ ^[0-9]{4,8}$ ]]; then
  die "Invalid --pin '${PIN}': expected 4 to 8 digits"
fi
[[ -n "${DRM_DEVICE}" ]] || die "--drm-device cannot be empty"

HOST_ADDR="${HOST#*@}"
CROSS_BIN="${ROOT_DIR}/core/target/${TARGET}/release/tvos-core"
HEALTH_URL="http://${HOST_ADDR}:8080/health"

# 1. Build client bundles locally
run_step "cd '${ROOT_DIR}/client' && npm ci && npm run build"

# 2. Sync repository / deployment artifacts to Pi
if [[ "${MODE}" == "native-pi" ]]; then
  run_step "rsync -az --delete --exclude '.git' --exclude 'core/target' --exclude 'client/node_modules' '${ROOT_DIR}/' '${HOST}:${REMOTE_STAGE}/'"
else
  if [[ "${DRY_RUN}" -eq 0 && ! -f "${CROSS_BIN}" ]]; then
    die "Missing prebuilt cross binary: ${CROSS_BIN}"
  fi
  run_step "ssh '${HOST}' 'mkdir -p ${REMOTE_STAGE}/bin ${REMOTE_STAGE}/client/apps/tv-shell/dist ${REMOTE_STAGE}/client/apps/phone-remote/dist'"
  run_step "rsync -az '${CROSS_BIN}' '${HOST}:${REMOTE_STAGE}/bin/tvos-core'"
  run_step "rsync -az '${ROOT_DIR}/client/apps/tv-shell/dist/tv-shell.js' '${HOST}:${REMOTE_STAGE}/client/apps/tv-shell/dist/tv-shell.js'"
  run_step "rsync -az --delete '${ROOT_DIR}/client/apps/phone-remote/dist/' '${HOST}:${REMOTE_STAGE}/client/apps/phone-remote/dist/'"
  run_step "rsync -az '${ROOT_DIR}/device/' '${HOST}:${REMOTE_STAGE}/device/'"
  run_step "rsync -az '${ROOT_DIR}/provisioning/' '${HOST}:${REMOTE_STAGE}/provisioning/'"
fi

# 3. Optional Pi 3B+ OS provisioning
if [[ "${PROVISION}" -eq 1 ]]; then
  run_step "ssh '${HOST}' 'sudo bash ${REMOTE_STAGE}/provisioning/pi3b-setup.sh'"
fi

# 4. Build tvos-core on Pi (native-pi) or locate synced cross binary
if [[ "${MODE}" == "native-pi" ]]; then
  run_step "ssh '${HOST}' 'cd ${REMOTE_STAGE} && cargo build --release --manifest-path core/Cargo.toml -p tvos-core'"
  REMOTE_BIN="${REMOTE_STAGE}/core/target/release/tvos-core"
else
  REMOTE_BIN="${REMOTE_STAGE}/bin/tvos-core"
fi

# 5. Install binaries, UI bundles, device scripts, sudoers, and systemd unit
PIN_CMD="sudo rm -f /etc/systemd/system/tvos-core.service.d/10-lan-pin.conf"
if [[ -n "${PIN}" ]]; then
  PIN_CMD="sudo install -d -m 0755 /etc/systemd/system/tvos-core.service.d && printf '[Service]\nEnvironment=\"ZEPHYR_LAN_PIN=${PIN}\"\n' | sudo tee /etc/systemd/system/tvos-core.service.d/10-lan-pin.conf >/dev/null"
fi

INSTALL_SCRIPT=$(cat <<EOF
set -euo pipefail
sudo install -d -o zephyr -g zephyr -m 0755 /opt/zephyr /opt/zephyr/phone-remote
sudo install -d -o zephyr -g zephyr -m 0750 /var/lib/zephyr
sudo install -o zephyr -g zephyr -m 0755 '${REMOTE_BIN}' /opt/zephyr/tvos-core
sudo install -o zephyr -g zephyr -m 0644 '${REMOTE_STAGE}/client/apps/tv-shell/dist/tv-shell.js' /opt/zephyr/tv-shell.js
sudo rsync -a --delete '${REMOTE_STAGE}/client/apps/phone-remote/dist/' /opt/zephyr/phone-remote/
sudo chown -R zephyr:zephyr /opt/zephyr/phone-remote
sudo install -m 0755 '${REMOTE_STAGE}/device/wifi-fallback.sh' /opt/zephyr/wifi-fallback.sh
sudo install -m 0755 '${REMOTE_STAGE}/device/ota-update.sh' /opt/zephyr/ota-update.sh
sudo install -m 0440 '${REMOTE_STAGE}/device/sudoers-tvos' /etc/sudoers.d/zephyr-tvos
sed 's|--drm /dev/dri/card0|--drm ${DRM_DEVICE}|g' '${REMOTE_STAGE}/device/tvos-core.service' | sudo tee /etc/systemd/system/tvos-core.service >/dev/null
sudo chmod 0644 /etc/systemd/system/tvos-core.service
${PIN_CMD}
sudo systemctl daemon-reload
sudo systemctl enable tvos-core.service
sudo systemctl restart tvos-core.service
EOF
)

if [[ "${DRY_RUN}" -eq 1 ]]; then
  printf '[dry-run] ssh %s <<REMOTE_INSTALL\n%s\nREMOTE_INSTALL\n' "${HOST}" "${INSTALL_SCRIPT}"
else
  printf '==> Installing Zephyr artifacts and restarting tvos-core.service on %s\n' "${HOST}"
  ssh "${HOST}" bash -s <<< "${INSTALL_SCRIPT}"
fi

# 6. Verify /health endpoint
if [[ "${DRY_RUN}" -eq 1 ]]; then
  printf '[dry-run] curl -sf %s\n' "${HEALTH_URL}"
  exit 0
fi

printf '==> Verifying %s\n' "${HEALTH_URL}"
for attempt in $(seq 1 15); do
  if response="$(curl -sf --max-time 3 "${HEALTH_URL}")"; then
    printf 'Health check passed (%s): %s\n' "${HEALTH_URL}" "${response}"
    exit 0
  fi
  sleep 2
done

echo "Error: Health check failed at ${HEALTH_URL} after 15 attempts." >&2
echo "Inspect logs with: ssh ${HOST} 'sudo journalctl -u tvos-core -n 80 --no-pager'" >&2
exit 1
