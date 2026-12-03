#!/usr/bin/env bash
# Spike S-02: idle memory of the desktop shell (SRS 12.2).
# Starts the app, leaves it idle on the home screen and samples, for the whole
# process tree (core + WebKit/WebView processes), the summed RSS, PSS and USS.
# RSS counts shared libraries in every process (upper bound); USS counts only the
# pages private to each process (lower bound: what is freed when the app quits);
# PSS splits shared pages among the processes that map them, so it also drops
# when another WebKitGTK app is running.
#
# Set APP_LOG=<file> to keep the app's stdout/stderr.
# Usage: scripts/measure-rss.sh <app-binary> [idle-seconds=600] [sample-every=60]
# Example: scripts/measure-rss.sh target/release/oly-desktop
set -euo pipefail

bin=${1:?usage: $0 <app-binary> [idle-seconds] [sample-every]}
idle=${2:-600}
every=${3:-60}

descendants() {
  local p
  for p in $(ps -o pid= --ppid "$1"); do
    echo "$p"
    descendants "$p"
  done
}

kib() { awk -v k="$2" '$1 == k":" {print $2}' "$1" 2>/dev/null || true; }

sample() {
  local root=$1 t=$2 rss=0 pss=0 uss=0 p r s u
  printf '%s\n' "--- t=${t}s"
  printf '%-8s %-28s %10s %10s %10s\n' PID NAME RSS_KiB PSS_KiB USS_KiB
  for p in "$root" $(descendants "$root"); do
    r=$(kib "/proc/$p/status" VmRSS)
    s=$(kib "/proc/$p/smaps_rollup" Pss)
    [ -z "$r" ] && continue
    u=$(( $(kib "/proc/$p/smaps_rollup" Private_Clean) + $(kib "/proc/$p/smaps_rollup" Private_Dirty) ))
    printf '%-8s %-28s %10s %10s %10s\n' "$p" "$(cat "/proc/$p/comm")" "$r" "${s:-0}" "$u"
    rss=$((rss + r))
    pss=$((pss + ${s:-0}))
    uss=$((uss + u))
  done
  printf 'TOTAL MiB: tree RSS %s | tree PSS %s | tree USS %s\n' "$((rss / 1024))" "$((pss / 1024))" "$((uss / 1024))"
}

"$bin" >"${APP_LOG:-/dev/null}" 2>&1 &
pid=$!
trap 'kill "$pid" 2>/dev/null || true' EXIT

for ((t = every; t <= idle; t += every)); do
  sleep "$every"
  kill -0 "$pid" 2>/dev/null || { wait "$pid" && st=0 || st=$?; echo "app exited early (status $st)" >&2; exit 1; }
  sample "$pid" "$t"
done
