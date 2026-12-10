#!/usr/bin/env bash
# Compare two Tachyon servers on /reverse?layer=street at Vienna points, beside Photon.
#   scripts/reverse_streets.sh <server-a-url> <server-b-url>
# A server is "v0.1.8 built" or "v0.1.9 built" only through its shard; the server code is the same.
set -euo pipefail
export LC_ALL=C
A=${1:-http://127.0.0.1:8790}
B=${2:-http://127.0.0.1:8789}
RAD=0.5
names() { curl -s "$1/reverse?lon=$2&lat=$3&radius=$RAD&limit=50&layer=street" | jq -r '[.features[].properties.name] | unique | .[]' | sort; }
printf "%-26s | %6s | %6s | %6s | %s\n" "LOCATION" "A" "B" "PHOTON" "B-ONLY (first 3)"
printf '%.0s-' {1..90}; echo
for spec in \
  "Grillgasse 22|16.41362|48.17258" "Stephansplatz|16.37298|48.20861" "Schwedenplatz|16.37705|48.21275" \
  "Westbahnhof|16.33812|48.19661" "Praterstern|16.39280|48.21803" "Schönbrunn|16.31270|48.18554" \
  "Karlsplatz|16.37250|48.20050" "Simmeringer Hptstr 130|16.41672|48.17402" "Favoritenstr 200|16.38500|48.17200" \
  "Lerchenfelder Str 80|16.34000|48.20800" "Hietzing Kennedyweg|16.29800|48.18900" "Brigittenau|16.36500|48.24000"; do
  IFS='|' read -r name lon lat <<<"$spec"
  names "$A" "$lon" "$lat" > /tmp/rs_a.txt
  names "$B" "$lon" "$lat" > /tmp/rs_b.txt
  names https://photon.komoot.io "$lon" "$lat" > /tmp/rs_p.txt
  printf "%-26s | %6s | %6s | %6s | %s\n" "$name" "$(grep -c . /tmp/rs_a.txt)" "$(grep -c . /tmp/rs_b.txt)" "$(grep -c . /tmp/rs_p.txt)" "$(comm -13 /tmp/rs_a.txt /tmp/rs_b.txt | head -3 | paste -sd ', ' -)"
done
