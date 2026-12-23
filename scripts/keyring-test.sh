#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
work="$(mktemp -d -t raica-keyring.XXXXXX)"
chmod 700 "$work"
started=()

finish() {
  for pid in "${started[@]}"; do
    kill "$pid" 2>/dev/null || true
  done
  rm -rf "$work"
}
trap finish EXIT

cat >"$work/bus.conf" <<CONF
<busconfig>
  <type>session</type>
  <listen>unix:path=$work/bus</listen>
  <policy context="default">
    <allow send_destination="*" eavesdrop="true"/>
    <allow eavesdrop="true"/>
    <allow own="*"/>
  </policy>
</busconfig>
CONF

dbus-daemon --config-file="$work/bus.conf" --nofork &
started+=($!)
for _ in $(seq 1 50); do
  [ -S "$work/bus" ] && break
  sleep 0.1
done

export DBUS_SESSION_BUS_ADDRESS="unix:path=$work/bus"

run() {
  cargo test -p raica-store --test system_keyring -- --ignored --test-threads=1 "$@"
}

DBUS_SESSION_BUS_ADDRESS="unix:path=$work/no-bus" RAICA_TEST_NO_PROVIDER=1 run reports_no_keyring

RAICA_TEST_NO_PROVIDER=1 run reports_no_keyring

mkdir -p "$work/home" "$work/run"
chmod 700 "$work/run"
printf 'raica' | env -u DISPLAY -u WAYLAND_DISPLAY HOME="$work/home" XDG_DATA_HOME="$work/home/data" \
  XDG_RUNTIME_DIR="$work/run" gnome-keyring-daemon --foreground --components=secrets --unlock >/dev/null &
started+=($!)
for _ in $(seq 1 50); do
  dbus-send --session --print-reply --dest=org.freedesktop.DBus /org/freedesktop/DBus \
    org.freedesktop.DBus.NameHasOwner string:org.freedesktop.secrets 2>/dev/null | grep -q true && break
  sleep 0.1
done

run stores_reads
RAICA_TEST_LOCKED=1 run a_locked_keyring
