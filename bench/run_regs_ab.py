"""Run a two-workload, session-paired experiment on a Meizu 21 Pro."""

import argparse
import json
import re
import shlex
import subprocess
import time
from functools import lru_cache
from pathlib import Path


# Offsets for kernel session numbers and comparison pair numbers, respectively.
CODEGEN_OFFSETS = {
    "A1": (0, 0), "B1": (0, 0),
    "B2": (28, 20), "A2": (0, 20),
    "A3": (28, 40), "B3": (0, 40),
}
INTERLEAVED_ORDER = "ABBABAAB"


@lru_cache(maxsize=1)
def release_artifacts():
    return json.loads(Path(__file__).with_name("release-artifacts.json").read_text())


def schedule(session):
    if session <= 8:
        workload = "sum" if (session - 1) % 4 < 2 else "ldp"
        short = session <= 4
    else:
        # Each workload gets both AB and BA in every eight formal runs.
        order = ("sum", "sum", "ldp", "ldp", "ldp", "ldp", "sum", "sum")
        workload = order[((session - 9) // 2) % len(order)]
        short = False
    iterations = 1000 if short else {"sum": 2000000, "ldp": 1500000}[workload]
    return workload, iterations


def residency(before, after):
    def counts(snapshot):
        return dict(tuple(map(int, line.split())) for line in snapshot.splitlines())

    start, end = counts(before), counts(after)
    if start.keys() != end.keys():
        raise ValueError("frequency table changed")
    delta = {k: end[k] - start[k] for k in start}
    if min(delta.values()) < 0 or sum(delta.values()) <= 0:
        raise ValueError("invalid frequency residency")
    return {k: v for k, v in delta.items() if v}


def validate_sched(row):
    load = row.get("sched_load")
    if load != ("peer" if row["session"] > 88 else "normal"):
        raise ValueError("scheduler workload differs from the expected block")
    if load == "peer" and (row.get("peer_cpu") != 2 or row.get("peer_wakes", 0) < 1):
        raise ValueError("missing pinned peer activity")
    events = [row.get(k, -1) for k in ("open_empty", "open_armed", "masked_empty", "masked_armed")]
    if min(*events, row.get("target_voluntary", -1), row.get("target_involuntary", -1)) < 0 or not sum(events):
        raise ValueError("missing scheduler callback or target switch counts")


def validate_outer_irq(row):
    frames = row["full_frames"]
    wide_clear, wide_masked, narrow_clear, narrow_masked = (
        row.get(name, -1) for name in ("wide_clear", "wide_masked", "narrow_clear", "narrow_masked"))
    if min(wide_clear, wide_masked, narrow_clear, narrow_masked) < 0 or wide_clear:
        raise ValueError("invalid incoming IRQ state at record publication")
    if row["mode"] == "A":
        valid = wide_masked == frames and narrow_clear == narrow_masked == 0
    else:
        valid = wide_masked == 0 and narrow_clear + narrow_masked == frames
    if not valid:
        raise ValueError("IRQ policy sample counts disagree with full frames or selected mode")


def parse(log, session, workload, n, experiment="regs", *, block=None, late_slot=False, sched_peer=False, invalid_trace=False):
    main, *chunks = re.split(r"^@@([^\n]+)\n", log, flags=re.M)
    meta = dict(zip(chunks[::2], chunks[1::2]))
    records = 3 * n + 3 if workload == "sum" else 4 * n + 5
    checksum = n * (n + 1) // 2 if workload == "sum" else 77

    def fields(pattern):
        m = re.search("^" + pattern + "$", main, re.M)
        if not m:
            raise ValueError(f"missing or invalid log line: {pattern}")
        return m.groups()

    pid, = fields(rf"ready pid=(\d+) entry_va=0x[0-9a-f]+ iterations={n} expected_insns={records}")
    fields(rf"tracing pid={pid} module=libktrace_bench_loop.so .* once=1 .*")
    mode = block[0] if block else INTERLEAVED_ORDER[(session - 1) % len(INTERLEAVED_ORDER)]
    kernel_session = session + (CODEGEN_OFFSETS[block][0] if block else 0)
    if late_slot or sched_peer:
        kernel_session += 88
    if experiment == "release":
        # The reference keeps main's machine code. Its original start line carries an arm tag.
        # Release session numbers are block-local runner ordinals.
        kernel_session = session
        entry, = fields(rf"ready pid={pid} entry_va=(0x[0-9a-f]+) iterations={n} expected_insns={records}")
        fields(rf"trace ref-{mode}01 pid={pid} ranges=1 entry={entry}")
        cli_digest, = fields(r"release_cli sha256=([0-9a-f]{64})")
        if cli_digest != release_artifacts()[mode]["cli_sha256"]:
            raise ValueError("wrong running CLI for release block")
    elif experiment == "drain":
        fields(rf"codegen-ab session={kernel_session} pid={pid} mode=A")
    else:
        fields(rf"{experiment}-ab session={kernel_session} pid={pid} mode={mode}")
    elapsed, = fields(rf"result sum={checksum} elapsed_ns=([1-9]\d*) ns_per_insn=[\d.]+")
    if re.findall(r"Cpus_allowed_list:\s*([0-9,-]+)$", main, re.M) != ["2", "5", "5"]:
        raise ValueError("unexpected affinity")
    size, dropped, peak = map(int, fields(rf"stopped: bytes=(\d+) steps={records} dropped=(\d+) atomic_skips=0 ext_skips=0 peak_buf=(\d+)MB"))
    fields(rf"running=0 waiting_mmap=0 pid={pid} .* active_threads=0 total_steps={records} dropped={dropped} atomic_skips=0 ext_skips=0 .*")
    fields(rf"{size + 416} trace.ktr")
    row = dict(experiment=experiment, session=kernel_session, workload=workload, iterations=n, target_pid=int(pid),
               mode=mode, dropped=dropped, elapsed_ns=int(elapsed), payload_bytes=size, peak_queue_mb=peak)
    if invalid_trace:
        eligible = (experiment == "sched" and session > 8) or (experiment == "release" and session > 4)
        if not eligible or not 0 < dropped < records or "verified_records=" in main:
            raise ValueError("expected a measured trace gap with a recorded drop")
        failed, = fields(r"Invalid record (\d+) \(expected PC \+0x[0-9a-f]+\)")
        if int(failed) >= records:
            raise ValueError("invalid replay failure position")
        row.update(outcome="invalid_trace", expected_records=records, failed_record=int(failed))
    else:
        if dropped:
            raise ValueError("trace lost records")
        fields(rf"verified_records={records}")
        frames, = fields(r"full_frames=(\d+)")
        counts, = fields(r"delta_histogram=([0-9,]+)")
        histogram = [int(v) for v in counts.split(",")]
        words = int(frames) * 33 + sum(i * v for i, v in enumerate(histogram))
        if (len(histogram) != 34 or int(frames) != (records + 255) // 256 or
                sum(histogram) + int(frames) != records or size != records * 40 + words * 8):
            raise ValueError("record counts, frame boundaries or payload size disagree")
        row.update(verified_records=records, full_frames=int(frames), delta_histogram=histogram)
    policy = re.search(r"^start_policy=(cooldown|paired)$", main, re.M)
    # Logs from the original runner predate this marker and always used cooldown.
    row["start_policy"] = policy[1] if policy else "cooldown"
    if session > 8:
        row.update(run=session - 8, pair=(session - 9) // 2 + 1)
    if experiment == "drain":
        counters = fields(rf"drain-ab pid={pid} mode={mode} empty=(\d+) small=(\d+) large=(\d+) "
                          r"errors=0 sleeps=(\d+) active_bytes=(\d+) cpu_ns=([1-9]\d*)")
        empty, small, large, sleeps, active_bytes, cpu_ns = map(int, counters)
        if sleeps != (small if mode == "B" else 0):
            raise ValueError("small drain sleep count differs from the selected mode")
        limit = 256 * 1024
        min_bytes = small + limit * large
        max_bytes = (limit - 1) * small + 2 * 1024 * 1024 * large
        if not min_bytes <= active_bytes <= min(max_bytes, int(size)):
            raise ValueError("drain size histogram disagrees with transferred bytes")
        row.update(kernel_mode="codegen-Oz", drain_empty=empty, drain_small=small, drain_large=large,
                   drain_sleeps=sleeps, drain_active_bytes=active_bytes, drain_thread_cpu_ns=cpu_ns)
    if experiment == "release":
        row.update(cli_sha256=cli_digest, kernel_marker=f"ref-{mode}01")
    if experiment == "cpuid":
        fields(rf"cpuid-check session={kernel_session} pid={pid} fallbacks=0")
        row["cpu_lookup_fallbacks"] = 0
    if experiment == "stepcount":
        global_steps, sharded_steps = map(int, fields(
            rf"stepcount-check session={kernel_session} pid={pid} global=(\d+) sharded=(\d+)"))
        expected = (records, 0) if mode == "A" else (0, records)
        if (global_steps, sharded_steps) != expected:
            raise ValueError("step counts disagree with the selected counter or trace length")
        row.update(global_steps=global_steps, sharded_steps=sharded_steps)
    if experiment == "hookcount":
        fields(rf"hookcount-check session={kernel_session} pid={pid} entry={mode} terminal={mode}")
        row.update(entry_counter=mode, terminal_counter=mode)
    if experiment == "slotcache":
        slot = 31 if late_slot else 0
        misses = int(mode == "B")
        fields(rf"slotcache-check session={kernel_session} pid={pid} slot={slot} misses={misses}")
        row.update(thread_slot=slot, slot_cache_misses=misses)
    if experiment == "slotmeta":
        slot = 31 if late_slot else 0
        stride = 320 if mode == "A" else 8
        fields(rf"slotmeta-check session={kernel_session} pid={pid} slot={slot} stride={stride} fallbacks=0")
        row.update(thread_slot=slot, metadata_stride=stride, metadata_fallbacks=0)
    if experiment == "sched":
        load = "peer" if sched_peer else "normal"
        fields(rf"sched_load={load}")
        row["sched_load"] = load
        if sched_peer:
            fields(r"peer_cpu=2")
            wakes, = fields(r"peer_wakes=([1-9]\d*)")
            row.update(peer_cpu=2, peer_wakes=int(wakes))
        counts = fields(rf"sched-check session={kernel_session} pid={pid} mode={mode} open_empty=(\d+) open_armed=(\d+) "
                        r"masked_empty=(\d+) masked_armed=(\d+)")
        row.update(zip(("open_empty", "open_armed", "masked_empty", "masked_armed"), map(int, counts)))
        voluntary, involuntary = fields(r"target_switches voluntary=(\d+) involuntary=(\d+)")
        row.update(target_voluntary=int(voluntary), target_involuntary=int(involuntary))
        validate_sched(row)
    if experiment == "outerirq":
        counts = fields(rf"outerirq-check session={kernel_session} pid={pid} wide_clear=(\d+) wide_masked=(\d+) "
                        r"narrow_clear=(\d+) narrow_masked=(\d+)")
        row.update(zip(("wide_clear", "wide_masked", "narrow_clear", "narrow_masked"), map(int, counts)))
        validate_outer_irq(row)
    if experiment == "insncache":
        words = 6 if workload == "sum" else 9
        misses = words - 1 if mode == "B" else 0
        start, end = fields(r"fixture_range=([0-9a-f]+)-([0-9a-f]+)")
        if int(end, 16) - int(start, 16) != 4 * words:
            raise ValueError("benchmark instruction range has the wrong size")
        fields(rf"tracing pid={pid} module=libktrace_bench_loop\.so base=0x[0-9a-f]+ ranges=2 entry=0x{start} once=1 .*")
        fields(rf"insncache-check session={kernel_session} pid={pid} words={words} misses={misses} outside=1")
        row.update(fixture_words=words, insn_cache_misses=misses, outside_reads=1)
    if not invalid_trace and (block or experiment in ("reginput", "drain", "cpuid", "stepcount", "hookcount", "slotcache", "slotmeta", "insncache", "outerirq", "sched")):
        ring_id, = fields(r"trace_ring=([0-9]+) ring_changes=0")
        if int(ring_id) >= 16:
            raise ValueError("unexpected trace ring index")
        row["ring_id"] = int(ring_id)
    if block:
        row["block"] = block
        if session > 8:
            row["pair"] = row["run"] + CODEGEN_OFFSETS[block][1]
    for k in (2, 5):
        # The short smoke runs can complete within one frequency-accounting tick.
        if session > 4:
            row[f"policy{k}_ticks"] = residency(meta[f"freq.{k}.before"], meta[f"freq.{k}.after"])
    row["thermal_status"] = [int(meta[f"severity.{w}"]) for w in ("before", "after")]
    for k, label in [(10, "soc_c"), (58, "skin_c")]:
        row[label] = [int(meta[f"temp.{k}.{w}"]) / 1000 for w in ("before", "after")]
    return row


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("device_dir", help="fresh absolute device directory containing the test binaries")
    parser.add_argument("results", type=Path)
    parser.add_argument("--serial", required=True)
    parser.add_argument("--experiment", choices=("regs", "reginput", "layout", "readcache", "codegen", "drain", "cpuid", "stepcount", "hookcount", "slotcache", "slotmeta", "insncache", "outerirq", "sched", "release"), default="regs")
    parser.add_argument("--record-drops", action="store_true", help="retain confirmed trace gaps and continue in order (formal scheduler trials or long release trials)")
    parser.add_argument("--sched-peer", action="store_true", help="run scheduler sessions 89–128 with a periodic peer on CPU 2")
    parser.add_argument("--late-slot", action="store_true", help="run the second slot-position block (sessions 89–128)")
    parser.add_argument("--block", choices=CODEGEN_OFFSETS, help="standalone compiler build block")
    parser.add_argument("--through", type=int, choices=range(1, 89), metavar="1..88")
    parser.add_argument("--cooldown-through-session", type=int, choices=range(0, 89, 2),
                        default=0, metavar="EVEN", help="apply the original 40 C gate through this session")
    args = parser.parse_args()
    if (args.experiment in ("codegen", "release")) != bool(args.block):
        parser.error("--block is required for standalone codegen or release builds only")
    if args.late_slot and args.experiment not in ("slotcache", "slotmeta"):
        parser.error("--late-slot requires slotcache or slotmeta")
    if args.record_drops and args.experiment not in ("sched", "release"):
        parser.error("--record-drops requires sched or release")
    if args.sched_peer and args.experiment != "sched":
        parser.error("--sched-peer requires sched")
    end = 28 if args.block else 88
    if args.late_slot or args.sched_peer:
        end = 40
    through = args.through or end
    if through > end:
        parser.error(f"this block ends at session {end}")
    if args.block and args.cooldown_through_session:
        parser.error("standalone blocks use paired start conditions")
    prefix = f"{args.experiment}-{args.block}" if args.block else args.experiment
    if args.late_slot:
        prefix = f"{args.experiment}-late"
    elif args.sched_peer:
        prefix = "sched-peer"
    args.results.mkdir(parents=True, exist_ok=True)
    adb = ["adb", "-s", args.serial, "shell", "su -c sh"]

    def shell(script):
        proc = subprocess.run(adb, input=script, text=True, stdout=subprocess.PIPE,
                              stderr=subprocess.STDOUT, timeout=150)
        return proc.returncode, proc.stdout

    rows = []
    for session in range(1, through + 1):
        workload, n = schedule(session)
        if args.block and session > 8:
            workload = ("sum", "ldp", "ldp", "sum")[(session - 9) % 4]
            n = 2000000 if workload == "sum" else 1500000
        name = f"{prefix}-{session:02d}"
        output = args.results / f"{name}.log"
        folder = shlex.quote(f"{args.device_dir}/{name}")
        policy = "cooldown" if session <= args.cooldown_through_session else "paired"
        error = args.results / f"{name}.error.log"
        if args.record_drops and error.exists() and output.exists():
            raise SystemExit(f"{name} has conflicting successful and failed logs")
        snapshots = 'for f in freq.* temp.* severity.*; do echo @@$f; cat "$f"; done'
        if not output.exists() and not (args.record_drops and error.exists()):
            cooldown = """polls=0
while [ "$(cat /sys/class/thermal/thermal_zone10/temp)" -gt 40000 ]; do
    if [ "$polls" -ge 30 ]; then echo cooldown; exit 75; fi
    sleep 1
    polls=$((polls + 1))
done""" if policy == "cooldown" else ""
            trial_env = "KTRACE_BENCH_SCHED_PEER=1 " if args.sched_peer else ""
            if args.experiment == "release":
                arm = args.block[0]
                digest = release_artifacts()[arm]["cli_sha256"]
                trial_env = f"KTRACE_RELEASE_ARM={arm} KTRACE_RELEASE_CLI_SHA256={digest} "
            elif args.experiment == "drain":
                mode = INTERLEAVED_ORDER[(session - 1) % len(INTERLEAVED_ORDER)]
                trial_env = f"KTRACE_BENCH_DRAIN_MODE={mode} "
            script = f"""set -eu
cd {shlex.quote(args.device_dir)}
{cooldown}
echo start_policy={policy}
{trial_env}KTRACE_BENCH_{args.experiment.upper()}_AB=1 taskset 1 sh ./run-meizu21pro.sh {folder} {n} {workload}
cd {folder}
{snapshots}
"""
            rc, log = shell(script)
            while rc == 75 and log.strip() == "cooldown":
                rc, log = shell(script)
            if rc:
                error.write_text(log)
                if not args.record_drops:
                    raise SystemExit(f"{name} failed: {log[-1600:]}")
            else:
                output.write_text(log)
        failed = args.record_drops and error.exists()
        saved = error if failed else output
        log = saved.read_text()
        if failed and "@@freq." not in log:
            rc, snapshots_log = shell(f"set -eu\ncd {folder}\n{snapshots}\n")
            if rc:
                raise SystemExit(f"unable to collect {name} snapshots: {snapshots_log}")
            log = log.rstrip() + "\n" + snapshots_log
            error.write_text(log)
        row = parse(log, session, workload, n, args.experiment, block=args.block,
                    late_slot=args.late_slot, sched_peer=args.sched_peer, invalid_trace=failed)
        if row["start_policy"] != policy:
            raise SystemExit(f"{name}: start policy differs from the saved run")
        if session > 8:
            rows.append(row)
        # Keep the four small traces available for independent decoder checks.
        if session > 4 and not failed:
            rc, log = shell(f"rm -f {folder}/trace.ktr\n")
            if rc:
                raise SystemExit(log)
        detail = f"dropped={row['dropped']}" if failed else f"{row['elapsed_ns']/row['verified_records']:.2f} ns/step"
        print(f"{name} {workload} {row['mode']} {detail}", flush=True)
        if not (args.results / f"{prefix}-{session + 1:02d}.log").exists():
            time.sleep(3)

    if through == end:
        filename = f"{prefix}.jsonl" if args.block else "formal.jsonl"
        if args.late_slot:
            filename = "formal-late.jsonl"
        elif args.sched_peer:
            filename = "formal-peer.jsonl"
        (args.results / filename).write_text("".join(json.dumps(r) + "\n" for r in rows))


if __name__ == "__main__":
    main()
