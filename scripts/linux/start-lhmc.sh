#!/usr/bin/env bash
set -euo pipefail
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
if [[ -x "$SCRIPT_DIR/lhmc-core" || -f "$SCRIPT_DIR/lhmc.example.toml" ]]; then
  REPO_ROOT="$SCRIPT_DIR"
else
  REPO_ROOT="$(cd "$SCRIPT_DIR/../.." && pwd)"
fi
cd "$REPO_ROOT"

CFG="lhmc.toml"
[[ -f "$CFG" ]] || { [[ -f "lhmc.local-pc.toml" ]] && CFG="lhmc.local-pc.toml"; } || CFG="lhmc.example.toml"

if pgrep -x lhmc-core >/dev/null 2>&1; then
  echo "[OK] LHMC Server laeuft bereits (http://localhost:8484)"
  exit 0
fi

if [[ -x "./lhmc-core" ]]; then
  BIN="./lhmc-core"
else
  BIN="./target/release/lhmc-core"
fi

echo "Starte LHMC Media-Core Server ($CFG)..."
exec "$BIN" --config "$CFG"
