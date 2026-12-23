#!/usr/bin/env bash
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
work="${CARGO_TARGET_DIR:-$root/target}/ssh-test"
name=raica-access-sshd
port=52222
client="$(command -v ssh)"

down() {
  docker rm -f "$name" >/dev/null 2>&1 || true
}

wrapper() {
  printf '%s\n' "Host *" "  UserKnownHostsFile $2" "  GlobalKnownHostsFile /dev/null" \
    "  IdentityFile $work/client" "  IdentitiesOnly yes" >"$2.config"
  printf '%s\n' '#!/bin/sh' "exec \"$client\" -F \"$2.config\" \"\$@\"" >"$1"
  chmod +x "$1"
}

issue() {
  rm -rf "$work"
  mkdir -p "$work/bin"
  ssh-keygen -q -t ed25519 -N "" -C raica-test -f "$work/client"
  ssh-keygen -q -t ed25519 -N "" -C raica-test -f "$work/host"
  printf '[127.0.0.1]:%s %s\n' "$port" "$(cut -d' ' -f1,2 "$work/host.pub")" >"$work/known_hosts"
  : >"$work/no_hosts"
  wrapper "$work/bin/ssh" "$work/known_hosts"
  wrapper "$work/bin/ssh-stranger" "$work/no_hosts"
  printf '%s\n' "Port $port" "ListenAddress 127.0.0.1" "HostKey /etc/ssh/raica_host" \
    "PasswordAuthentication no" "KbdInteractiveAuthentication no" "AllowTcpForwarding yes" \
    >"$work/sshd_config"
}

up() {
  down
  issue
  docker run -d --rm --name "$name" --network host --add-host db.tunnel.test:127.0.0.1 \
    -v "$work:/work:ro" alpine:3.22 sh -c '
      apk add --no-cache openssh-server >/dev/null &&
      adduser -D tunnel && sed -i "s/^tunnel:!/tunnel:*/" /etc/shadow &&
      install -d -m 700 -o tunnel -g tunnel /home/tunnel/.ssh &&
      install -m 600 -o tunnel -g tunnel /work/client.pub /home/tunnel/.ssh/authorized_keys &&
      install -m 600 /work/host /etc/ssh/raica_host &&
      exec /usr/sbin/sshd -D -e -f /work/sshd_config' >/dev/null
  for _ in $(seq 1 60); do
    if "$work/bin/ssh" -o BatchMode=yes -o ConnectTimeout=2 -p "$port" tunnel@127.0.0.1 true 2>/dev/null; then
      echo "SSH test server is up, ssh wrappers in $work/bin"
      return
    fi
    sleep 1
  done
  echo "SSH test server did not start" >&2
  docker logs "$name" >&2 || true
  exit 1
}

case "${1:-}" in
  up) up ;;
  down) down ;;
  *)
    echo "usage: $0 up|down" >&2
    exit 2
    ;;
esac
