#!/usr/bin/env bash
# S-01 in one command: build, run the matrix, print results/summary.md.
# Knobs (env): ENGINES="webkit chrome"  CPUS="all 0-3"  LADDERS="0"  REPS=3  SECONDS_PER_SCENARIO=10
set -euo pipefail
cd "$(dirname "$0")"

ENGINES=${ENGINES:-"webkit chrome"}
CPUS=${CPUS:-"all 0-3"}
LADDERS=${LADDERS:-"0"}
REPS=${REPS:-3}
SECS=${SECONDS_PER_SCENARIO:-10}

pnpm install --frozen-lockfile
pnpm build
(cd src-tauri && cargo build --release -j 4)
mkdir -p results

for ladder in $LADDERS; do
  for engine in $ENGINES; do
    for cpu in $CPUS; do
      pin=()
      [ "$cpu" != all ] && pin=(taskset -c "$cpu")
      for rep in $(seq 1 "$REPS"); do
        out="results/$engine-ladder$ladder-cpu$cpu-$rep.json"
        q="ladder=$ladder&seconds=$SECS&label=$engine/cpu$cpu/$rep"
        echo "== $out (load $(cut -d' ' -f1-3 /proc/loadavg))" | tee -a results/runs.log
        # A run that hangs (window hidden, compositor hiccup) is logged and skipped, not fatal.
        if [ "$engine" = webkit ]; then
          S01_OUT="$out" S01_QUERY="$q" timeout 180 "${pin[@]}" src-tauri/target/release/s01-canvas || echo "!! failed $out" | tee -a results/runs.log
        else
          timeout 180 "${pin[@]}" node scripts/chrome.mjs "$out" "$q" || echo "!! failed $out" | tee -a results/runs.log
        fi
      done
    done
  done
done

node scripts/summarize.mjs results | tee results/summary.md
