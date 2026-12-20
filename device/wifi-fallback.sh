#!/usr/bin/env bash
set -euo pipefail

WIFI_IFACE="${WIFI_IFACE:-wlan0}"
AP_SSID="${AP_SSID:-Zephyr-Setup}"
AP_CON_NAME="${AP_CON_NAME:-zephyr-setup-ap}"
AP_IP_CIDR="${AP_IP_CIDR:-192.168.4.1/24}"
CONNECTIVITY_WAIT_SECS="${CONNECTIVITY_WAIT_SECS:-15}"
NMCLI_BIN="${NMCLI_BIN:-nmcli}"
HOSTAPD_BIN="${HOSTAPD_BIN:-hostapd}"
HOSTAPD_CONF="${HOSTAPD_CONF:-/run/zephyr-hostapd.conf}"

is_online() {
  if command -v "${NMCLI_BIN}" >/dev/null 2>&1; then
    "${NMCLI_BIN}" -t -f TYPE,STATE device 2>/dev/null | grep -Eq '^(ethernet|wifi):connected$' && return 0
  fi
  ip route get 1.1.1.1 >/dev/null 2>&1
}

start_nmcli_ap() {
  "${NMCLI_BIN}" connection delete "${AP_CON_NAME}" >/dev/null 2>&1 || true
  "${NMCLI_BIN}" connection add type wifi ifname "${WIFI_IFACE}" con-name "${AP_CON_NAME}" \
    autoconnect no ssid "${AP_SSID}" 802-11-wireless.mode ap 802-11-wireless.band bg \
    ipv4.method shared ipv4.addresses "${AP_IP_CIDR}"
  "${NMCLI_BIN}" connection up "${AP_CON_NAME}"
}

start_hostapd_ap() {
  printf 'interface=%s\ndriver=nl80211\nssid=%s\nhw_mode=g\nchannel=6\nwmm_enabled=0\nauth_algs=1\nignore_broadcast_ssid=0\n' \
    "${WIFI_IFACE}" "${AP_SSID}" >"${HOSTAPD_CONF}"
  ip addr flush dev "${WIFI_IFACE}" || true
  ip addr add "${AP_IP_CIDR}" dev "${WIFI_IFACE}"
  ip link set "${WIFI_IFACE}" up
  exec "${HOSTAPD_BIN}" "${HOSTAPD_CONF}"
}

for (( elapsed = 0; elapsed < CONNECTIVITY_WAIT_SECS; elapsed++ )); do
  if is_online; then
    echo "Network connectivity active; skipping fallback AP."
    exit 0
  fi
  sleep 1
done

echo "No active network after ${CONNECTIVITY_WAIT_SECS}s; starting fallback AP ${AP_SSID} on ${WIFI_IFACE}."
if command -v "${NMCLI_BIN}" >/dev/null 2>&1; then
  start_nmcli_ap
elif command -v "${HOSTAPD_BIN}" >/dev/null 2>&1; then
  start_hostapd_ap
else
  echo "Neither ${NMCLI_BIN} nor ${HOSTAPD_BIN} is available to start fallback AP." >&2
  exit 1
fi
