#!/bin/sh
# Version aus Cargo.toml. Mit Argument: prüft, ob der Release-Tag dazu passt.
set -eu
cd "$(dirname "$0")/.."
v=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
if [ $# -gt 0 ] && [ "${1#v}" != "$v" ]; then
  echo "Release-Tag $1 passt nicht zur Version $v in Cargo.toml" >&2
  exit 1
fi
echo "$v"
