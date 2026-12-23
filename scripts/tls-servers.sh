#!/usr/bin/env bash
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
certs="${CARGO_TARGET_DIR:-$root/target}/tls-test"
names=(raica-pg-tls raica-mysql-tls)

down() {
  docker rm -f "${names[@]}" >/dev/null 2>&1 || true
}

authority() {
  openssl req -x509 -newkey rsa:2048 -nodes -days 30 -subj "/CN=$2" \
    -addext "basicConstraints=critical,CA:TRUE" -addext "keyUsage=critical,keyCertSign,cRLSign" \
    -keyout "$certs/$1.key" -out "$certs/$1.pem" 2>/dev/null
}

issue() {
  rm -rf "$certs"
  mkdir -p "$certs"
  authority ca "Raica test CA"
  authority other-ca "Unrelated CA"
  openssl req -newkey rsa:2048 -nodes -subj "/CN=raica test server" \
    -keyout "$certs/server.key" -out "$certs/server.csr" 2>/dev/null
  printf '%s\n' "basicConstraints=CA:FALSE" "extendedKeyUsage=serverAuth" "subjectAltName=IP:127.0.0.1,DNS:db.tunnel.test" \
    >"$certs/server.ext"
  openssl x509 -req -in "$certs/server.csr" -CA "$certs/ca.pem" -CAkey "$certs/ca.key" -CAcreateserial \
    -days 30 -extfile "$certs/server.ext" -out "$certs/server.pem" 2>/dev/null
}

prepare() {
  echo "mkdir /tls && cp /certs/server.pem /certs/server.key /certs/ca.pem /tls/ && chown -R $1:$1 /tls && chmod 600 /tls/server.key && exec docker-entrypoint.sh"
}

up() {
  down
  issue
  docker run -d --rm --name raica-pg-tls -e POSTGRES_PASSWORD=raica -e POSTGRES_DB=raica \
    -p 127.0.0.1:55434:5432 -v "$certs:/certs:ro" --entrypoint sh postgres:17-alpine -c \
    "$(prepare postgres) postgres -c ssl=on -c ssl_cert_file=/tls/server.pem -c ssl_key_file=/tls/server.key" >/dev/null
  docker run -d --rm --name raica-mysql-tls -e MYSQL_ROOT_PASSWORD=raica -e MYSQL_DATABASE=raica \
    -p 127.0.0.1:53307:3306 -v "$certs:/certs:ro" --entrypoint sh mysql:8.4 -c \
    "$(prepare mysql) mysqld --require-secure-transport=ON --ssl-ca=/tls/ca.pem --ssl-cert=/tls/server.pem --ssl-key=/tls/server.key" >/dev/null
  for _ in $(seq 1 90); do
    if docker exec raica-pg-tls pg_isready -h 127.0.0.1 -U postgres >/dev/null 2>&1 &&
      docker exec raica-mysql-tls mysql -h127.0.0.1 -uroot -praica -e 'select 1' >/dev/null 2>&1; then
      echo "TLS test servers are up, certificates in $certs"
      return
    fi
    sleep 2
  done
  echo "TLS test servers did not start" >&2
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
