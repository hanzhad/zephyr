#!/usr/bin/env bash
set -euo pipefail

[[ $# -ge 2 ]] || { echo "Usage: $0 <bundle.tar.gz> <expected-sha256|checksum-file>" >&2; exit 2; }
BUNDLE_PATH="$1"
CHECKSUM_ARG="$2"
INSTALL_ROOT="${INSTALL_ROOT:-/opt/zephyr}"
RELEASES_DIR="${RELEASES_DIR:-${INSTALL_ROOT}/releases}"
CURRENT_LINK="${CURRENT_LINK:-${INSTALL_ROOT}/current}"
SERVICE_NAME="${SERVICE_NAME:-tvos-core.service}"
HEALTH_URL="${HEALTH_URL:-http://127.0.0.1:8080/health}"
HEALTH_RETRIES="${HEALTH_RETRIES:-10}"
HEALTH_DELAY_SECS="${HEALTH_DELAY_SECS:-1}"
SKIP_SYSTEMCTL="${SKIP_SYSTEMCTL:-0}"

[[ -f "${BUNDLE_PATH}" ]] || { echo "Bundle not found: ${BUNDLE_PATH}" >&2; exit 1; }
EXPECTED_SHA="$([[ -f "${CHECKSUM_ARG}" ]] && awk '{print $1}' "${CHECKSUM_ARG}" | head -n 1 || printf '%s' "${CHECKSUM_ARG}")"
ACTUAL_SHA="$(sha256sum "${BUNDLE_PATH}" | awk '{print $1}')"
if [[ "${ACTUAL_SHA,,}" != "${EXPECTED_SHA,,}" ]]; then
  echo "SHA-256 mismatch: expected ${EXPECTED_SHA}, got ${ACTUAL_SHA}" >&2
  exit 1
fi

STAGE_DIR="${RELEASES_DIR}/release-$(date +%Y%m%d%H%M%S)-$$"
mkdir -p "${STAGE_DIR}"
if tar -tzf "${BUNDLE_PATH}" | head -n 1 | grep -q '^zephyr/'; then
  tar -xzf "${BUNDLE_PATH}" --strip-components=1 -C "${STAGE_DIR}"
else
  tar -xzf "${BUNDLE_PATH}" -C "${STAGE_DIR}"
fi

PREV_TARGET=""
[[ -L "${CURRENT_LINK}" ]] && PREV_TARGET="$(readlink -f "${CURRENT_LINK}")"

swap_symlink() {
  local tmp_link="${CURRENT_LINK}.tmp.$$"
  ln -sfn "$1" "${tmp_link}"
  mv -Tf "${tmp_link}" "${CURRENT_LINK}"
}

restart_service() {
  [[ "${SKIP_SYSTEMCTL}" == "1" ]] || systemctl restart "${SERVICE_NAME}"
}

check_health() {
  for (( attempt = 1; attempt <= HEALTH_RETRIES; attempt++ )); do
    curl -fsS --max-time 2 "${HEALTH_URL}" >/dev/null 2>&1 && return 0
    (( attempt < HEALTH_RETRIES && HEALTH_DELAY_SECS > 0 )) && sleep "${HEALTH_DELAY_SECS}"
  done
  return 1
}

swap_symlink "${STAGE_DIR}"
restart_service

if check_health; then
  echo "OTA update succeeded: ${CURRENT_LINK} -> ${STAGE_DIR}"
  exit 0
fi

echo "Healthcheck failed at ${HEALTH_URL}; rolling back." >&2
if [[ -n "${PREV_TARGET}" && -d "${PREV_TARGET}" ]]; then
  swap_symlink "${PREV_TARGET}"
  restart_service || true
  echo "Rolled back ${CURRENT_LINK} -> ${PREV_TARGET}" >&2
else
  rm -f "${CURRENT_LINK}"
fi
exit 1
