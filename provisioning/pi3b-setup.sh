#!/usr/bin/env bash
set -euo pipefail

if [[ "${EUID}" -ne 0 ]]; then
  echo "Run pi3b-setup.sh as root (sudo)." >&2
  exit 1
fi

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

apt-get update
apt-get install -y --no-install-recommends \
  pipewire \
  pipewire-alsa \
  wireplumber \
  systemd-zram-generator \
  libmpv2 \
  libdrm2 \
  libgbm1 \
  libegl1 \
  libgles2

if ! id -u zephyr >/dev/null 2>&1; then
  useradd --system --create-home --shell /usr/sbin/nologin \
    --groups video,render,input,audio zephyr
else
  usermod -aG video,render,input,audio zephyr
fi

install -d -o zephyr -g zephyr -m 0750 /var/lib/zephyr
install -d -o zephyr -g zephyr -m 0755 /opt/zephyr

install -m 0644 "${SCRIPT_DIR}/99-uinput.rules" /etc/udev/rules.d/99-uinput.rules
install -m 0644 "${SCRIPT_DIR}/zram.conf" /etc/systemd/zram-generator.conf

install -d -m 0755 /etc/systemd/journald.conf.d
install -m 0644 "${SCRIPT_DIR}/journald.conf" /etc/systemd/journald.conf.d/zephyr.conf

BOOT_CONFIG="/boot/firmware/config.txt"
if [[ ! -f "${BOOT_CONFIG}" && -f "/boot/config.txt" ]]; then
  BOOT_CONFIG="/boot/config.txt"
fi
if [[ -f "${BOOT_CONFIG}" ]]; then
  if ! grep -q "vc4-kms-v3d,cma-256" "${BOOT_CONFIG}"; then
    printf '\n# Zephyr tvOS Pi 3B+ KMS/CMA overlay\n' >> "${BOOT_CONFIG}"
    cat "${SCRIPT_DIR}/config.txt" >> "${BOOT_CONFIG}"
  fi
fi

udevadm control --reload-rules
udevadm trigger
systemctl daemon-reload
systemctl restart systemd-journald
systemctl restart systemd-zram-setup@zram0.service || true

echo "Pi 3B+ provisioning complete. Reboot to apply KMS/CMA firmware settings."
