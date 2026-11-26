#!/bin/bash
# Makes a DASH address into a local stream with the app's own engine and decodes it with ffmpeg,
# counting decode errors (a wrong key or a bad join shows up as thousands of them).
# usage: tests/trydash.sh <name> <address, keys after #clearkey=> [seconds to decode]
cd "$(dirname "$0")/.."
T=$(mktemp -d)
(timeout $(( ${3:-30} + 40 )) target/release/nebula-native --dash "$2" > $T/url 2> $T/log &)
sleep 5
L=$(head -1 $T/url)
echo "== $1: $(tail -1 $T/log | cut -c1-100)"
timeout 20 ffprobe -v error -show_entries stream=codec_name,width,height,channels -of compact "$L" 2>&1 | head -3
timeout $(( ${3:-30} + 25 )) ffmpeg -v error -i "$L" -t ${3:-30} -f null - > $T/ff 2>&1
echo "decoded ${3:-30} s: $(wc -l < $T/ff) error line(s)"; head -3 $T/ff | cut -c1-150
