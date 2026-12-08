#!/bin/bash
# Feeds a DASH address, put together by the app's engine, to GStreamer's MP4 demuxer (the family a TV's
# player is built on) and reports how much picture and sound comes out of it in the given seconds.
# usage: tests/trygst.sh <name> <address> [seconds]
cd "$(dirname "$0")/.."
T=$(mktemp -d)
(timeout $(( ${3:-12} + 20 )) target/release/nebula-native --dash "$2" > $T/url 2> $T/log &)
sleep 5
L=$(head -1 $T/url)
timeout -s INT ${3:-12} gst-launch-1.0 -q souphttpsrc location="$L" ! qtdemux name=d d.video_0 ! queue ! filesink location=$T/v.bin d.audio_0 ! queue ! filesink location=$T/a.bin > $T/gst 2>&1
echo "== $1: picture $(stat -c %s $T/v.bin 2>/dev/null || echo 0) bytes, sound $(stat -c %s $T/a.bin 2>/dev/null || echo 0) bytes in ${3:-12} s; engine: $(tail -1 $T/log | cut -c7-80)"
grep -i -E 'error|warn' $T/gst | head -3 | cut -c1-220
