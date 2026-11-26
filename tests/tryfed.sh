#!/bin/bash
# Plays a DASH address the frame-fed way through the stand-in player (a clock, no television),
# then has ffmpeg decode the two streams exactly as they were handed over.
# usage: tests/tryfed.sh <name> <address, keys after #clearkey=> [seconds to run] [speed] [jumps a:b,c:d]
cd "$(dirname "$0")/.."
T=$(mktemp -d)
NEBULA_FEED_FAKE=${4:-8} NEBULA_FEED_DUMP=$T NEBULA_FEED_JUMPS=$5 NEBULA_FEED_FROM=$6 timeout ${3:-25} target/release/nebula-native --fed "$2" > /dev/null 2> $T/log
echo "== $1 (exit $?)"
grep -E "fed: (loading|first picture|frames begin|jump|everything|ended|FAILED|Loaded|Playing)|fed: .*refused|dash:" $T/log | sed -E 's#(https?://[^/ "]+)/[^ "]*#\1/…#g' | cut -c1-230 | head -14
tail -1 $T/log | cut -c1-120
grep -c "^v " $T/feed.log | sed 's/^/pictures fed: /'; grep -c "^a " $T/feed.log | sed 's/^/sound frames fed: /'
grep -E "^(load|seek|flush|eos)" $T/feed.log | cut -c1-1200 | head -8
# Times must never run backwards by more than a picture group, and sound must stay near the picture.
awk '$1=="v"{v=$2} $1=="a"{a=$2; if (v>0) { d=(a-v)/1e9; if (d<0) d=-d; if (d>m) m=d } } END { printf "largest gap between sound and picture as fed: %.2f s\n", m }' $T/feed.log
for s in video audio; do
  echo "$s: $(ffprobe -v error -show_entries stream=codec_name,profile,width,height,channels,sample_rate,r_frame_rate -of compact $T/$s.es 2>&1 | head -2 | tr '\n' ' ')"
  ffmpeg -v error -i $T/$s.es -f null - > $T/ff.$s 2>&1; echo "  decode: $(wc -l < $T/ff.$s) error line(s), $(ffprobe -v error -count_packets -show_entries stream=nb_read_packets -of csv=p=0 $T/$s.es 2>/dev/null) packet(s)"; head -2 $T/ff.$s | cut -c1-140
done
rm -rf $T
