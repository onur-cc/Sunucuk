. "$(dirname "$0")/env.sh"; rm -f shots/*.bmp
SUNUCUK_CLICKS="$1" timeout 110 ./home/sunucuk.exe 2>&1 | tail -30
for f in shots/*.bmp; do [ -f "$f" ] && powershell -NoProfile -File "$(cygpath -w ../join.ps1)" "$(cygpath -w "$WS/${f%.bmp}.png")" 1 "$(cygpath -w "$WS/$f")"; done; rm -f shots/*.bmp; ls shots
