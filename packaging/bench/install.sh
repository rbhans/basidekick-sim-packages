#!/bin/sh
# Installs BASidekick Bench for this user: one program in ~/.local/bin, and
# something to double-click that opens it as a page in the browser.
set -e
cd "$(dirname "$0")"
BIN="$HOME/.local/bin"
mkdir -p "$BIN"
install -m 755 basidekick-bench "$BIN/"
# a download from a browser is quarantined on macOS, and a program with no
# window can't be opened by right-clicking it
command -v xattr >/dev/null && xattr -d com.apple.quarantine "$BIN/basidekick-bench" 2>/dev/null || true

# Opened by a double-click it keeps its results in one folder that is easy to
# find, whatever folder the click came from.
KEPT='~/BASidekick Bench'
case "$(uname -s)" in
  Darwin)
    mkdir -p "$HOME/Applications"
    OPENER="$HOME/Applications/BASidekick Bench.command"
    printf '%s\n' '#!/bin/sh' \
      '# Opens BASidekick Bench as a page in your browser. Close this window to close it.' \
      "exec \"$BIN/basidekick-bench\" app --folder \"$KEPT\"" > "$OPENER"
    chmod 755 "$OPENER"
    HOW="double-click \"BASidekick Bench\" in the Applications folder of your home folder"
    ;;
  *)
    SHARE="${XDG_DATA_HOME:-$HOME/.local/share}"
    mkdir -p "$SHARE/applications"
    OPENER="$SHARE/applications/com.basidekick.bench.desktop"
    printf '%s\n' '[Desktop Entry]' 'Type=Application' 'Name=BASidekick Bench' \
      'Comment=A building with no window, for an AI agent to work' \
      "Exec=\"$BIN/basidekick-bench\" app --folder \"$KEPT\"" \
      'Terminal=true' 'Categories=Development;Science;' > "$OPENER"
    command -v update-desktop-database >/dev/null && update-desktop-database "$SHARE/applications" || true
    HOW="pick BASidekick Bench from your applications"
    ;;
esac

echo "Installed $BIN/basidekick-bench."
echo "To open it in your browser, $HOW."
case ":$PATH:" in
  *":$BIN:"*) echo "Or in a terminal: basidekick-bench app" ;;
  *) echo "Or in a terminal: $BIN/basidekick-bench app   ($BIN isn't on your PATH)" ;;
esac
echo "Opened by a double-click, it keeps its results in the BASidekick Bench folder in your home folder."
# on a Mac, show where the thing to double-click is, when a person is there to see it
if [ "$(uname -s)" = Darwin ] && [ -t 1 ]; then open -R "$OPENER" 2>/dev/null || true; fi
