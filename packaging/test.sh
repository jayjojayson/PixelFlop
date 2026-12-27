#!/usr/bin/env bash
# Alle Tests. Scheitert einer, steht der Grund auch als Hinweis am Lauf, lesbar ohne Protokoll.
set -uo pipefail
log=$(mktemp)
fail=0
run() {
  echo "== cargo test $*"
  cargo test --locked --no-fail-fast "$@" 2>&1 | tee "$log"
  local code=${PIPESTATUS[0]}
  [ "$code" = 0 ] && return
  fail=1
  # Ein Absturz hinterlässt kein „panicked at“, deshalb auch Signale, Speicher- und Linkerfehler suchen.
  local why
  why=$(grep -aE -A3 'panicked at|signal: |SIG[A-Z]+|STATUS_|No space left|out of memory|^error|has been running for|\.\.\. FAILED' "$log" | head -40)
  [ -n "$why" ] || why=$(tail -25 "$log")
  if [ -n "${GITHUB_ACTIONS:-}" ]; then
    why=${why//'%'/%25}
    why=${why//$'\r'/}
    printf '::error title=cargo test %s (Code %s)::%s\n' "$*" "$code" "${why//$'\n'/%0A}"
  fi
}
run -p pixelflop-core -p pixelflop-cad -p pixelflop-sys -p pixelflop-update
run -p pixelflop --lib --bins --test remote --test ai
# Jeder Oberflächentest öffnet ein eigenes Grafikgerät. Nacheinander, denn der Vulkan-Treiber
# ohne Grafikkarte belegt für jedes alle Kerne und viel Speicher.
for t in ui cad photos i18n gpu; do run -p pixelflop --test "$t" -- --test-threads=1; done
exit "$fail"
