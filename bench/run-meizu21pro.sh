#!/system/bin/sh
set -eu
if [ "$#" -lt 2 ] || [ "$#" -gt 3 ]; then
    echo "Usage: sh $0 new-run-directory iterations [sum|ldp]" >&2
    exit 2
fi
root_dir=$(cd "$(dirname "$0")" && pwd)
run_dir=$1
n=$2
case "${3:-sum}" in
    sum) set -- ;;
    ldp) set -- --ldp ;;
    *) echo "Unknown workload: $3" >&2; exit 2 ;;
esac
cli=/data/local/tmp/ktrace
trace_cli=$cli
case "${KTRACE_RELEASE_ARM:-}" in
    A|B) trace_cli="$root_dir/ktrace-$KTRACE_RELEASE_ARM" ;;
    "") ;;
    *) echo "Invalid release arm" >&2; exit 2 ;;
esac
if [ "${KTRACE_BENCH_DRAIN_AB:-0}" = 1 ]; then trace_cli="$root_dir/ktrace-drain-ab"; fi
policy=/sys/devices/system/cpu/cpufreq
mkdir "$run_dir"
cd "$run_dir"
status=$("$cli" status)
case "$status" in
    "running=0 waiting_mmap=0 "*) ;;
    *) echo "$status" >&2; exit 1 ;;
esac
bench_pid=
cli_pid=
peer_pid=
cleanup() {
    if [ -n "$peer_pid" ]; then kill -TERM "$peer_pid" 2>/dev/null || true; fi
    if [ -n "$cli_pid" ]; then kill -TERM "$cli_pid" 2>/dev/null || true; fi
    if [ -n "$bench_pid" ]; then kill -TERM "$bench_pid" 2>/dev/null || true; fi
}
trap cleanup EXIT
trap 'exit 1' HUP INT TERM
export LD_LIBRARY_PATH="$root_dir"
taskset 04 "$root_dir/ktrace_bench" --wait "$@" "$n" > sample.log 2>&1 &
bench_pid=$!
wait_log() {
    pattern=$1
    logfile=$2
    child=$3
    attempts=0
    until [ -e "$logfile" ] && grep -q "$pattern" "$logfile"; do
        if ! kill -0 "$child" 2>/dev/null || [ "$attempts" -gt 150 ]; then
            cat "$logfile"; return 1
        fi
        attempts=$((attempts+1))
        sleep 0.02
    done
}
wait_log '^ready ' sample.log "$bench_pid"
read -r _ pid_field entry_field _ < sample.log
[ "${pid_field#pid=}" = "$bench_pid" ]
trace_sample() {
    entry=${entry_field#entry_va=}
    if [ "${KTRACE_BENCH_INSNCACHE_AB:-0}" = 1 ]; then
        range=$(sed -n 's/^fixture_range=\([0-9a-f]*-[0-9a-f]*\)$/\1/p' sample.log)
        [ -n "$range" ] || exit 1
        set -- --range "$range"
    else
        set --
    fi
    exec taskset 20 "$trace_cli" trace "$bench_pid" libktrace_bench_loop.so --entry-va "$entry" "$@" --once --loop-limit 0 --duration 20 --out trace.ktr
}
trace_sample > cli.log 2>&1 &
cli_pid=$!
wait_log '^tracing pid=' cli.log "$cli_pid"
if [ -n "${KTRACE_RELEASE_ARM:-}" ]; then
    digest=$(sha256sum /proc/"$cli_pid"/exe)
    digest=${digest%% *}
    [ "$digest" = "$KTRACE_RELEASE_CLI_SHA256" ] || { echo "Unexpected release CLI digest $digest" >&2; exit 1; }
    echo "release_cli sha256=$digest"
    ready_entry=${entry_field#entry_va=}
    kernel_tag=$(dmesg | sed -n "s/.*ktrace: \(trace ref-${KTRACE_RELEASE_ARM}01 pid=$bench_pid ranges=[0-9][0-9]* entry=$ready_entry\)\$/\1/p" | tail -1)
    [ -n "$kernel_tag" ] || { echo "Missing release KPM marker for $pid_field" >&2; exit 1; }
    echo "$kernel_tag"
fi
grep Cpus_allowed_list /proc/"$bench_pid"/status
grep Cpus_allowed_list /proc/"$cli_pid"/task/*/status
snapshot() {
    for zone in 10 58; do
        cat "/sys/class/thermal/thermal_zone$zone/temp" > "temp.$zone.$1"
    done
    for cluster in 2 5; do
        cat "$policy/policy$cluster/stats/time_in_state" > "freq.$cluster.$1"
    done
}
dumpsys thermalservice | sed -n 's/^Thermal Status: //p' > severity.before
if [ "${KTRACE_BENCH_SCHED_AB:-0}" = 1 ]; then
    if [ "${KTRACE_BENCH_SCHED_PEER:-0}" = 1 ]; then
        taskset 04 "$root_dir/ktrace_bench" --sched-peer > peer.log 2>&1 &
        peer_pid=$!
        wait_log '^peer_ready$' peer.log "$peer_pid"
        awk '/^Cpus_allowed_list:/ { print "peer_cpu=" $2 }' /proc/"$peer_pid"/status
        echo sched_load=peer
    else
        echo sched_load=normal
    fi
fi
snapshot before
kill -USR1 "$bench_pid"
wait "$bench_pid"
bench_pid=
snapshot after
if [ -n "$peer_pid" ]; then
    kill -TERM "$peer_pid"
    wait "$peer_pid"
    peer_pid=
    cat peer.log
fi
dumpsys thermalservice | sed -n 's/^Thermal Status: //p' > severity.after
wait "$cli_pid"
cli_pid=
cat sample.log cli.log
label=
if [ "${KTRACE_BENCH_IRQ_AB:-0}" = 1 ]; then label=irq-ab; fi
if [ "${KTRACE_BENCH_REGS_AB:-0}" = 1 ]; then label=regs-ab; fi
if [ "${KTRACE_BENCH_REGINPUT_AB:-0}" = 1 ]; then label=reginput-ab; fi
if [ "${KTRACE_BENCH_CPUID_AB:-0}" = 1 ]; then label=cpuid-ab; fi
if [ "${KTRACE_BENCH_STEPCOUNT_AB:-0}" = 1 ]; then label=stepcount-ab; fi
if [ "${KTRACE_BENCH_HOOKCOUNT_AB:-0}" = 1 ]; then label=hookcount-ab; fi
if [ "${KTRACE_BENCH_SLOTCACHE_AB:-0}" = 1 ]; then label=slotcache-ab; fi
if [ "${KTRACE_BENCH_SCHED_AB:-0}" = 1 ]; then label=sched-ab; fi
if [ "${KTRACE_BENCH_OUTERIRQ_AB:-0}" = 1 ]; then label=outerirq-ab; fi
if [ "${KTRACE_BENCH_INSNCACHE_AB:-0}" = 1 ]; then label=insncache-ab; fi
if [ "${KTRACE_BENCH_SLOTMETA_AB:-0}" = 1 ]; then label=slotmeta-ab; fi
if [ "${KTRACE_BENCH_LAYOUT_AB:-0}" = 1 ]; then label=layout-ab; fi
if [ "${KTRACE_BENCH_READCACHE_AB:-0}" = 1 ]; then label=readcache-ab; fi
if [ "${KTRACE_BENCH_CODEGEN_AB:-0}" = 1 ]; then label=codegen-ab; fi
if [ "${KTRACE_BENCH_DRAIN_AB:-0}" = 1 ]; then label=codegen-ab; fi
if [ -n "$label" ]; then
    tag=$(dmesg | sed -n "s/.*ktrace: \($label session=[0-9][0-9]* pid=[0-9][0-9]* mode=[AB]\)\$/\1/p" | tail -1)
    case "$tag" in
        "$label session="*" $pid_field mode="[AB]) echo "$tag" ;;
        *) echo "Missing $label mode for $pid_field" >&2; exit 1 ;;
    esac
fi
if [ "$label" = cpuid-ab ]; then
    dmesg | sed -n 's/.*ktrace: \(cpuid-check session=[0-9][0-9]* pid=[0-9][0-9]* fallbacks=[0-9][0-9]*\)$/\1/p' | tail -1
elif [ "$label" = stepcount-ab ]; then
    dmesg | sed -n 's/.*ktrace: \(stepcount-check session=[0-9][0-9]* pid=[0-9][0-9]* global=[0-9][0-9]* sharded=[0-9][0-9]*\)$/\1/p' | tail -1
elif [ "$label" = hookcount-ab ]; then
    dmesg | sed -n 's/.*ktrace: \(hookcount-check session=[0-9][0-9]* pid=[0-9][0-9]* entry=[AB-] terminal=[AB-]\)$/\1/p' | tail -1
elif [ "$label" = slotcache-ab ]; then
    dmesg | sed -n 's/.*ktrace: \(slotcache-check session=[0-9][0-9]* pid=[0-9][0-9]* slot=[0-9][0-9]* misses=[0-9][0-9]*\)$/\1/p' | tail -1
elif [ "$label" = sched-ab ]; then
    dmesg | sed -n 's/.*ktrace: \(sched-check session=[0-9][0-9]* pid=[0-9][0-9]* mode=[AB] open_empty=[0-9][0-9]* open_armed=[0-9][0-9]* masked_empty=[0-9][0-9]* masked_armed=[0-9][0-9]*\)$/\1/p' | tail -1
elif [ "$label" = outerirq-ab ]; then
    dmesg | sed -n 's/.*ktrace: \(outerirq-check session=[0-9][0-9]* pid=[0-9][0-9]* wide_clear=[0-9][0-9]* wide_masked=[0-9][0-9]* narrow_clear=[0-9][0-9]* narrow_masked=[0-9][0-9]*\)$/\1/p' | tail -1
elif [ "$label" = insncache-ab ]; then
    dmesg | sed -n 's/.*ktrace: \(insncache-check session=[0-9][0-9]* pid=[0-9][0-9]* words=[0-9][0-9]* misses=[0-9][0-9]* outside=[0-9][0-9]*\)$/\1/p' | tail -1
elif [ "$label" = slotmeta-ab ]; then
    dmesg | sed -n 's/.*ktrace: \(slotmeta-check session=[0-9][0-9]* pid=[0-9][0-9]* slot=[0-9][0-9]* stride=[0-9][0-9]* fallbacks=[0-9][0-9]*\)$/\1/p' | tail -1
fi
"$cli" status
wc -c trace.ktr
"$root_dir/ktrace_bench_verify" trace.ktr "$n" "$@"
