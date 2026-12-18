#!/usr/bin/env bash
set -euo pipefail
if pkill -x lhmc-core 2>/dev/null; then
  echo "[OK] LHMC Server wurde beendet."
else
  echo "[INFO] LHMC Server lief nicht."
fi
