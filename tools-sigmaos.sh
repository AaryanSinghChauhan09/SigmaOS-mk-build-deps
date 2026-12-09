#!/usr/bin/env bash
# SigmaOS interconnect hook for SigmaOS-mk-build-deps.
set -euo pipefail
cmd="${1:-status}"
case "$cmd" in
  status) echo "mk-build-deps: $(command -v mk-build-deps || echo 'sigmaos build pending')" ;;
  *) echo "usage: tools-sigmaos.sh {status}" >&2; exit 2 ;;
esac
