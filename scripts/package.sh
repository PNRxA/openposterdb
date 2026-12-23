#!/usr/bin/env bash
# Packs a built server and web UI into dist/openposterdb-<version>-linux-<arch>.tar.gz. For the release workflow:
#
#     package.sh <version> <x86_64|arm64> <server binary> <web files>
set -euo pipefail

[[ $# -eq 4 && -f "$3" && -f "$4/index.html" ]] || {
  echo "Usage: $0 <version> <x86_64|arm64> <server binary> <web files>" >&2
  exit 1
}

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
name="openposterdb-$1-linux-$2"
work=$(mktemp -d)
trap 'rm -r "$work"' EXIT

mkdir "$work/$name"
cp "$3" "$work/$name/openposterdb"
cp -R "$4" "$work/$name/web"
cp "$root/api/.env.example" "$root/LICENSE" "$root/README.md" "$root/Caddyfile.example" "$work/$name/"
cp -R "$root/docs" "$work/$name/docs"
chmod -R u=rwX,go=rX "$work/$name"
chmod 755 "$work/$name/openposterdb"

mkdir -p "$root/dist"
tar -C "$work" --sort=name --owner=0 --group=0 --numeric-owner -czf "$root/dist/$name.tar.gz" "$name"
echo "dist/$name.tar.gz"
