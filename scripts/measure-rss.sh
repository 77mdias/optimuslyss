#!/usr/bin/env bash
# Spike S-02: idle memory of the desktop shell (SRS 12.2).
# Starts the app, leaves it idle on the home screen and samples, for the whole
# process tree (core + WebKit/WebView processes), the summed RSS, PSS and USS.
# RSS counts shared libraries in every process (upper bound); USS counts only the
# pages private to each process (lower bound: what is freed when the app quits);
# PSS splits shared pages among the processes that map them, so it also drops
# when another WebKitGTK app is running. Pages in swap are in none of these, so
# SwapPss (swap split like PSS) gets its own column: read PSS + SwapPss under
# memory pressure.
#
# The core sets PR_SET_DUMPABLE 0 (threat model req. 25), so its smaps_rollup
# cannot be read from outside: the app is started with OLY_MEMORY_REPORT and the
# core writes its own numbers there every 30 s. Any other process of the tree
# that cannot be read stops the script with an error (no silent gaps).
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

# Value in KiB of field $1 in text $2 (0 if absent).
kib() { awk -v k="$1" '$1 == k":" {v = $2} END {print v + 0}' <<<"$2"; }
# Value of key $1 in the core's `key=value` report $2.
field() { awk -F= -v k="$1" '$1 == k {v = $2} END {print v + 0}' <<<"$2"; }

fail() {
  echo "error: cannot read /proc/$1/$2 ($(ps -o comm= -p "$1" 2>/dev/null || echo '?')); the totals would be wrong." >&2
  if [ "$1" = "$pid" ]; then
    echo "The core writes its own numbers to OLY_MEMORY_REPORT every 30 s; none from pid $1 in $report yet." >&2
  fi
  exit 1
}

report=$(mktemp)

sample() {
  local root=$1 t=$2 rss=0 pss=0 uss=0 swp=0 p st sm r s u w
  printf '%s\n' "--- t=${t}s"
  printf '%-8s %-28s %10s %10s %10s %12s\n' PID NAME RSS_KiB PSS_KiB USS_KiB SwapPss_KiB
  for p in "$root" $(descendants "$root"); do
    # Exited between listing and reading: nothing to count.
    [ -d "/proc/$p" ] || continue
    st=$(cat "/proc/$p/status" 2>/dev/null) || { [ -d "/proc/$p" ] || continue; fail "$p" status; }
    name=$(awk '$1 == "Name:" {print $2}' <<<"$st")
    if sm=$(cat "/proc/$p/smaps_rollup" 2>/dev/null) && [ -n "$sm" ]; then
      r=$(kib VmRSS "$st")
      s=$(kib Pss "$sm")
      u=$(($(kib Private_Clean "$sm") + $(kib Private_Dirty "$sm")))
      w=$(kib SwapPss "$sm")
    elif [ "$p" = "$root" ] && grep -qx "pid=$p" "$report" 2>/dev/null; then
      # The core is not dumpable: use the numbers it wrote itself.
      rep=$(cat "$report")
      r=$(field Rss "$rep")
      s=$(field Pss "$rep")
      u=$(field USS "$rep")
      w=$(field SwapPss "$rep")
      name="$name(self-report)"
    else
      [ -d "/proc/$p" ] || continue
      fail "$p" smaps_rollup
    fi
    printf '%-8s %-28s %10s %10s %10s %12s\n' "$p" "$name" "$r" "$s" "$u" "$w"
    rss=$((rss + r))
    pss=$((pss + s))
    uss=$((uss + u))
    swp=$((swp + w))
  done
  printf 'TOTAL MiB: tree RSS %s | tree PSS %s | tree USS %s | tree SwapPss %s\n' \
    "$((rss / 1024))" "$((pss / 1024))" "$((uss / 1024))" "$((swp / 1024))"
}

OLY_MEMORY_REPORT="$report" "$bin" >"${APP_LOG:-/dev/null}" 2>&1 &
pid=$!
trap 'kill "$pid" 2>/dev/null || true; rm -f "$report"' EXIT

for ((t = every; t <= idle; t += every)); do
  sleep "$every"
  kill -0 "$pid" 2>/dev/null || { wait "$pid" && st=0 || st=$?; echo "app exited early (status $st)" >&2; exit 1; }
  sample "$pid" "$t"
done
