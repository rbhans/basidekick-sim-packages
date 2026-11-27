#!/bin/sh
# Runs one local model through every case of every task, the way
# docs/trials.md lays down, and adds the results up.
#
#   examples/trials.sh <ollama model> [thinking level]
#
# Results go to trials/<model>[-<thinking>]/, one file a run, with the
# numbers in report.json beside them. A run already there is left alone,
# so a set that was stopped carries on where it was.
#
# SEEDS and TRIALS are docs/trials.md's, and every task is run. Set SEEDS,
# TRIALS or TASKS in the environment to try something smaller: such a run
# isn't a Trials run, and its folder says so.
set -eu

model=${1:?give an Ollama model, e.g. examples/trials.sh qwen3:8b}
think=${2:-}
seeds=${SEEDS:-"11 12"}
trials=${TRIALS:-3}
only=${TASKS:-}
bench=${BENCH:-basidekick-bench}
here=$(cd "$(dirname "$0")" && pwd)

name=$(printf %s "$model" | tr '/:' '--')
[ -n "$think" ] && name="$name-$think"
[ "$seeds" = "11 12" ] && [ "$trials" = 3 ] && [ -z "$only" ] || name="$name-not-the-procedure"
out=trials/$name
mkdir -p "$out"

# every task and how many cases it has, from the program itself
"$bench" list | awk '/^[a-z]/ { task = $1 } /^    case/ { n[task] = $2 } END { for (t in n) print t, n[t] }' | sort |
while read -r task cases; do
    case " $only " in "  " | *" $task "*) ;; *) continue ;; esac
    for seed in $seeds; do
        case=1
        while [ "$case" -le "$cases" ]; do
            trial=1
            while [ "$trial" -le "$trials" ]; do
                file=$out/$task-seed$seed-case$case-trial$trial.json
                if [ ! -s "$file" ]; then
                    # a run that fails its checks exits 2, and is a result like any other
                    python3 "$here/ollama-agent.py" "$model" ${think:+--think "$think"} \
                        --log "${file%.json}.log" -- \
                        "$bench" run "$task" --seed "$seed" --case "$case" --out "$file" \
                        >/dev/null 2>"${file%.json}.txt" < /dev/null || true
                    printf '%s seed %s case %s trial %s: %s\n' "$task" "$seed" "$case" "$trial" \
                        "$(sed -n 2p "${file%.json}.txt")"
                fi
                trial=$((trial + 1))
            done
            case=$((case + 1))
        done
    done
done

"$bench" report --json "$out/report.json" "$out"/*-trial*.json
