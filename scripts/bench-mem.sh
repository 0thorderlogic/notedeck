#!/usr/bin/env bash
# Memory benchmark for NoteDeck on Linux.
#
# Builds the release binary, starts it on a throw-away profile with a generated library, leaves it
# idle on the Home screen, and prints the memory (PSS) of the app and its WebKit processes.
#
#   scripts/bench-mem.sh                   build, then measure
#   scripts/bench-mem.sh --bin PATH        measure an existing binary (no build)
#   scripts/bench-mem.sh --runs 3          report the median of several launches
#   scripts/bench-mem.sh --label Before    title of the table
#
# Your own config, libraries and indexes are never touched: XDG_* point into a temporary folder.
# A display is needed (a window opens for about 20 seconds per run).
set -euo pipefail

repo="$(cd "$(dirname "$0")/.." && pwd)"
bin="" label="NoteDeck memory" runs=1
early=8 settled=20

while [ $# -gt 0 ]; do
  case "$1" in
    --bin) bin="$2"; shift 2 ;;
    --label) label="$2"; shift 2 ;;
    --runs) runs="$2"; shift 2 ;;
    -h|--help) sed -n '2,14p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) echo "unknown option: $1" >&2; exit 2 ;;
  esac
done

[ "$(uname -s)" = Linux ] || { echo "Linux only (reads /proc)" >&2; exit 1; }
[ -n "${DISPLAY:-}${WAYLAND_DISPLAY:-}" ] || { echo "a display is needed" >&2; exit 1; }

if [ -z "$bin" ]; then
  echo "building the release binary..." >&2
  if cargo tauri --version >/dev/null 2>&1; then
    (cd "$repo/src-tauri" && cargo tauri build --no-bundle) >&2
  else
    (cd "$repo/ui-wasm" && trunk build --release) >&2
    # custom-protocol: embed the UI, as `cargo tauri build` does.
    (cd "$repo/src-tauri" && cargo build --release --features tauri/custom-protocol) >&2
  fi
  bin="$repo/src-tauri/target/release/notedeck"
fi
[ -x "$bin" ] || { echo "no binary at $bin" >&2; exit 1; }

work="$(mktemp -d "${TMPDIR:-/tmp}/notedeck-bench.XXXXXX")"
app=""
stop_app() {
  if [ -n "$app" ] && kill -0 "$app" 2>/dev/null; then
    kill "$app" 2>/dev/null || true
    for _ in $(seq 50); do kill -0 "$app" 2>/dev/null || break; sleep 0.1; done
    kill -9 "$app" 2>/dev/null || true
  fi
  [ -n "$app" ] && wait "$app" 2>/dev/null || true
  app=""
}
trap 'stop_app; rm -rf "$work"' EXIT
trap 'exit 130' INT TERM

# Two libraries of plain text formats: the same files on every run.
make_library() { # dir, number of notes
  local dir="$1" count="$2" i
  mkdir -p "$dir/notes" "$dir/data" "$dir/web" "$dir/src"
  for i in $(seq "$count"); do
    {
      printf -- '---\ntags: [bench, topic%d]\nstatus: draft\n---\n# Note %d\n\nSee [[Note %d]] and $x^2$.\n\n' $((i % 9)) "$i" $((i % count + 1))
      awk -v s="$i" 'BEGIN { for (l = 0; l < 120; l++) printf "Paragraph %d of note %d with words alpha%d beta%d gamma%d to index.\n\n", l, s, l * s % 997, l + s, s % 31 }'
    } > "$dir/notes/Note $i.md"
  done
  for i in 1 2 3 4; do
    awk -v s="$i" 'BEGIN { print "id,name,value"; for (l = 0; l < 60000; l++) printf "%d,row %d of %d,%d\n", l, l, s, l * 7 % 1013 }' > "$dir/data/table $i.csv"
    awk -v s="$i" 'BEGIN { print "<html><head><title>Page</title></head><body>"; for (l = 0; l < 8000; l++) printf "<p>Page %d line <b>%d</b></p>\n", s, l; print "</body></html>" }' > "$dir/web/page $i.html"
    awk -v s="$i" 'BEGIN { for (l = 0; l < 90000; l++) printf "2026-01-01 12:00:00 server%d INFO request %d done\n", s, l }' > "$dir/src/server $i.log"
  done
}

descendants() { # pid
  local child
  for child in $(cat /proc/"$1"/task/*/children 2>/dev/null); do
    echo "$child"
    descendants "$child"
  done
}

mem_kb() { # pid: PSS, or RSS where smaps_rollup can't be read
  awk '/^Pss:/ { print $2; ok = 1; exit } END { exit !ok }' "/proc/$1/smaps_rollup" 2>/dev/null ||
    awk '/^VmRSS:/ { print $2; exit }' "/proc/$1/status" 2>/dev/null || echo 0
}

sample() { # -> "app web net other" in kB
  local a w=0 n=0 o=0 pid cmd kb
  a="$(mem_kb "$app")"
  for pid in $(descendants "$app"); do
    # /proc/PID/comm is cut at 15 characters, so look at argv[0].
    cmd="$(tr '\0' '\n' < "/proc/$pid/cmdline" 2>/dev/null | head -n1)" || true
    kb="$(mem_kb "$pid")"; kb="${kb:-0}"
    case "$cmd" in
      *WebKitWebProcess*) w=$((w + kb)) ;;
      *WebKitNetworkProcess*) n=$((n + kb)) ;;
      *) o=$((o + kb)) ;;
    esac
  done
  if [ "$w" -eq 0 ]; then echo "no WebKitWebProcess found under PID $app" >&2; return 1; fi
  echo "$a $w $n $o"
}

echo "generating the benchmark library..." >&2
make_library "$work/lib-a" 400
make_library "$work/lib-b" 200

run_once() { # index
  local home="$work/run-$1"
  mkdir -p "$home/config/dev.notedeck.app" "$home/cache" "$home/data"
  # Fresh index every time, so the run includes indexing.
  rm -rf "$work"/lib-?/.notedeck
  cat > "$home/config/dev.notedeck.app/config.json" <<JSON
{ "roots": [ { "id": 1, "path": "$work/lib-a", "name": "Bench A" },
             { "id": 2, "path": "$work/lib-b", "name": "Bench B" } ],
  "next_id": 3, "theme": "dark", "font_size": 15, "sidebar_width": 290, "autosave": true }
JSON
  XDG_CONFIG_HOME="$home/config" XDG_CACHE_HOME="$home/cache" XDG_DATA_HOME="$home/data" \
    "$bin" > "$home/log" 2>&1 &
  app=$!
  sleep "$early"
  if ! kill -0 "$app" 2>/dev/null; then echo "the app exited early:" >&2; cat "$home/log" >&2; exit 1; fi
  sample >> "$work/early"
  sleep $((settled - early))
  sample >> "$work/settled"
  stop_app
}

for r in $(seq "$runs"); do
  echo "run $r of $runs (${settled}s)..." >&2
  run_once "$r"
done

median() { # file, awk expression
  awk "{ print $2 }" "$1" | sort -n | awk '{ v[NR] = $1 } END { m = NR % 2 ? v[(NR + 1) / 2] : (v[NR / 2] + v[NR / 2 + 1]) / 2; printf "%.1f", m / 1024 }'
}
row() { # name, awk expression
  printf '| %s | %s | %s |\n' "$1" "$(median "$work/early" "$2")" "$(median "$work/settled" "$2")"
}

echo
echo "### $label"
echo
echo "PSS in MB, median of $runs run(s), WebKitGTK $(pkg-config --modversion webkit2gtk-4.1 2>/dev/null || echo '?')"
echo
echo "| Process | ${early}s (startup) | ${settled}s (settled) |"
echo "|---|---:|---:|"
row "notedeck" '$1'
row "WebKitWebProcess" '$2'
row "WebKitNetworkProcess" '$3'
if awk '$4 > 0 { found = 1 } END { exit !found }' "$work/early" "$work/settled"; then row "other children" '$4'; fi
row "**Total**" '$1 + $2 + $3 + $4'
