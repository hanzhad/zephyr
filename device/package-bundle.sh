#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
TARGET="${1:-aarch64-unknown-linux-gnu}"
OUT_DIR="${2:-${ROOT_DIR}/dist}"

BIN_PATH="${ROOT_DIR}/core/target/${TARGET}/release/tvos-core"
TV_SHELL_PATH="${ROOT_DIR}/client/apps/tv-shell/dist/tv-shell.js"
PHONE_REMOTE_DIR="${ROOT_DIR}/client/apps/phone-remote/dist"
SERVICE_PATH="${ROOT_DIR}/device/tvos-core.service"

for required in "${BIN_PATH}" "${TV_SHELL_PATH}" "${SERVICE_PATH}"; do
  if [[ ! -f "${required}" ]]; then
    echo "Missing required file: ${required}" >&2
    exit 1
  fi
done

if [[ ! -d "${PHONE_REMOTE_DIR}" ]]; then
  echo "Missing required directory: ${PHONE_REMOTE_DIR}" >&2
  exit 1
fi

STAGE_DIR="$(mktemp -d)"
trap 'rm -rf "${STAGE_DIR}"' EXIT

mkdir -p "${STAGE_DIR}/zephyr/phone-remote" "${OUT_DIR}"
cp "${BIN_PATH}" "${STAGE_DIR}/zephyr/tvos-core"
chmod 0755 "${STAGE_DIR}/zephyr/tvos-core"
cp "${TV_SHELL_PATH}" "${STAGE_DIR}/zephyr/tv-shell.js"
cp -R "${PHONE_REMOTE_DIR}/." "${STAGE_DIR}/zephyr/phone-remote/"
cp "${SERVICE_PATH}" "${STAGE_DIR}/zephyr/tvos-core.service"

ARCHIVE="${OUT_DIR}/zephyr-${TARGET}.tar.gz"
tar -C "${STAGE_DIR}" -czf "${ARCHIVE}" zephyr
echo "Packaged ${ARCHIVE}"
