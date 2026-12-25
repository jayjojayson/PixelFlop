#!/usr/bin/env bash
# Hängt die Pakete aus einem Ordner an das Release $TAG und ergänzt dort die Prüfsummen.
# Aufruf: packaging/publish.sh <Ordner>. Braucht GH_TOKEN und GH_REPO, optional KEY (minisign ohne Passwort).
set -euo pipefail
dir=$1
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# Bereits vorhandene Prüfsummen anderer Systeme behalten, gleichnamige ersetzen.
: > "$work/alt"
if gh release view "$TAG" --json assets --jq '.assets[].name' | grep -qx SHA256SUMS; then
  gh release download "$TAG" --pattern SHA256SUMS --output "$work/alt" --clobber
fi
(cd "$dir" && sha256sum -- *) > "$work/neu"
awk 'NR == FNR { neu[$2] = 1; print; next } !($2 in neu)' "$work/neu" "$work/alt" | sort -k2 > "$work/SHA256SUMS"
cat "$work/SHA256SUMS"

gh release upload "$TAG" "$dir"/* --clobber
if [ -n "${KEY:-}" ]; then
  command -v minisign > /dev/null || { sudo apt-get update && sudo apt-get install -y minisign; }
  (umask 077 && printf '%s\n' "$KEY" > "$work/key")
  minisign -S -W -s "$work/key" -m "$work/SHA256SUMS"
  gh release upload "$TAG" "$work/SHA256SUMS.minisig" --clobber
fi
# Zuletzt: Erst mit dieser Datei bietet die App das Update an, und nur für Systeme, deren Paket schon da ist.
gh release upload "$TAG" "$work/SHA256SUMS" --clobber
