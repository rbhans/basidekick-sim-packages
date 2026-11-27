#!/bin/sh
# Installs BASidekick Bench for this user: one program, in ~/.local/bin.
set -e
cd "$(dirname "$0")"
BIN="$HOME/.local/bin"
mkdir -p "$BIN"
install -m 755 basidekick-bench "$BIN/"
# a download from a browser is quarantined on macOS, and a program with no
# window can't be opened by right-clicking it
command -v xattr >/dev/null && xattr -d com.apple.quarantine "$BIN/basidekick-bench" 2>/dev/null || true
echo "Installed $BIN/basidekick-bench."
case ":$PATH:" in
  *":$BIN:"*) echo "Open it in your browser with: basidekick-bench app" ;;
  *) echo "$BIN isn't on your PATH. Add it, or open it in your browser with: $BIN/basidekick-bench app" ;;
esac
