#!/usr/bin/env bash
# Launches an app in the iOS simulator, checks that it stays up and that it drew
# something, and leaves screenshots in build/.
#
#   tests/ios_simulator.sh APP BUNDLE_ID
set -euo pipefail
app="$1"; id="$2"; out="$(cd "$(dirname "$0")/.." && pwd)/build"
device="$(xcrun simctl list devices available -j | python3 -c '
import json, sys
devices = [d for rt, ds in sorted(json.load(sys.stdin)["devices"].items()) if "iOS" in rt for d in ds]
print([d["udid"] for d in devices if d["name"].startswith("iPhone")][-1])')"
xcrun simctl boot "$device" || true
xcrun simctl bootstatus "$device" -b >/dev/null
xcrun simctl install "$device" "$app"
launched="$(xcrun simctl launch "$device" "$id")"; pid="${launched##* }"
echo "$launched"
sleep 5
xcrun simctl io "$device" screenshot "$out/ios-1.png"
kill -0 "$pid" || { echo "the app exited"; xcrun simctl spawn "$device" log show --last 2m --predicate 'process == "rngapp"' | tail -50; exit 1; }
# A blank or black screen compresses to almost nothing.
size="$(stat -f %z "$out/ios-1.png")"
[ "$size" -gt 60000 ] || { echo "the screenshot looks blank ($size bytes)"; exit 1; }
xcrun simctl shutdown "$device"
echo ok
