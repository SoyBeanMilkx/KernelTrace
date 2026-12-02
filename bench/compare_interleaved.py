"""Analyze consecutive A/B pairs from one experimental KPM."""

import argparse
import json
from pathlib import Path
from statistics import median

from compare_batches import load_runs, matched, summarize
from run_regs_ab import schedule, validate_outer_irq, validate_sched


def session_pairs(runs):
    if len(runs) % 2 or sorted(runs) != list(range(1, len(runs) + 1)):
        raise ValueError("expected complete, consecutively numbered pairs")
    if len({row.get("experiment") for row in runs.values()}) > 1:
        raise ValueError("expected a single experiment per input file")
    start = runs[1]["session"]
    if start < 1 or start % 2 == 0:
        raise ValueError("first run must begin on a session-pair boundary")

    pairs = []
    for index in range(1, len(runs) + 1, 2):
        first, second = runs[index], runs[index + 1]
        for row in (first, second):
            failed = row.get("outcome") == "invalid_trace"
            if not failed and row.get("experiment") in ("reginput", "drain", "cpuid", "stepcount", "hookcount", "slotcache", "slotmeta", "insncache", "outerirq", "sched") and not 0 <= row.get("ring_id", -1) < 16:
                raise ValueError(f"invalid trace ring for run {row['run']}")
            session = start + row["run"] - 1
            if row["session"] != session or row["mode"] != "ABBABAAB"[(session - 1) % 8]:
                raise ValueError(f"unexpected kernel session or mode for run {row['run']}")
            if row["pair"] != (index + 1) // 2:
                raise ValueError(f"unexpected pair number for run {row['run']}")
            if row.get("experiment") == "sched":
                validate_sched(row)
                if row["sched_load"] != runs[1]["sched_load"]:
                    raise ValueError("analyze scheduler workloads separately")
            if failed:
                workload, n = schedule(session if session <= 88 else session - 88)
                expected = 3 * n + 3 if workload == "sum" else 4 * n + 5
                if (row["experiment"] != "sched" or row["workload"] != workload or row["iterations"] != n
                        or row["expected_records"] != expected or not 0 < row["dropped"] < expected
                        or not 0 <= row["failed_record"] < expected or row["start_policy"] != "paired"):
                    raise ValueError(f"invalid failed-trace evidence for run {row['run']}")
            if row.get("experiment") == "outerirq":
                validate_outer_irq(row)
            if row.get("experiment") == "insncache":
                words = {"sum": 6, "ldp": 9}[row["workload"]]
                expected_misses = words - 1 if row["mode"] == "B" else 0
                if (row.get("fixture_words"), row.get("insn_cache_misses"), row.get("outside_reads")) != (words, expected_misses, 1):
                    raise ValueError(f"instruction cache evidence disagrees for run {row['run']}")
            if row.get("experiment") in ("slotcache", "slotmeta"):
                if (session <= 88) != (start <= 88):
                    raise ValueError("analyze slot positions separately")
                expected_slot = 0 if session <= 88 else 31
                if row.get("thread_slot") != expected_slot:
                    raise ValueError(f"unexpected thread slot for run {row['run']}")
                if row["experiment"] == "slotcache":
                    if row.get("slot_cache_misses") != int(row["mode"] == "B"):
                        raise ValueError(f"unexpected slot cache misses for run {row['run']}")
                else:
                    stride = 320 if row["mode"] == "A" else 8
                    if (row.get("metadata_stride"), row.get("metadata_fallbacks")) != (stride, 0):
                        raise ValueError(f"unexpected metadata scan for run {row['run']}")
        if (first.get("expected_records", first.get("verified_records")) !=
                second.get("expected_records", second.get("verified_records")) or
                first.get("workload") != second.get("workload")):
            raise ValueError(f"workloads differ in pair {first['pair']}")
        if first.get("start_policy") != second.get("start_policy"):
            raise ValueError(f"start policies differ in pair {first['pair']}")
        if first.get("outcome") == "invalid_trace" or second.get("outcome") == "invalid_trace":
            continue
        pairs.append((first, second) if first["mode"] == "A" else (second, first))
    return pairs


def pair_summary(pairs):
    result = summarize(pairs)
    result.pop("runs", None)
    result["pairs"] = [a["pair"] for a, b in pairs]
    return result


def by_order(pairs):
    return {
        "both": pair_summary(pairs),
        "AB": pair_summary([(a, b) for a, b in pairs if a["session"] < b["session"]]),
        "BA": pair_summary([(a, b) for a, b in pairs if b["session"] < a["session"]]),
    }


def drain_activity(pairs):
    result = {"count": len(pairs)}
    if pairs:
        for index, mode in enumerate(("A", "B")):
            runs = [pair[index] for pair in pairs]
            calls = [r["drain_empty"] + r["drain_small"] + r["drain_large"] for r in runs]
            result[mode] = {
                "median_drain_calls": median(calls),
                "median_small_drains": median(r["drain_small"] for r in runs),
                "median_small_sleeps": median(r["drain_sleeps"] for r in runs),
                "median_drain_thread_cpu_ms": median(r["drain_thread_cpu_ns"] for r in runs) / 1e6,
                "max_writer_queue_mb": max(r["peak_queue_mb"] for r in runs),
            }
    return result


def scheduler_activity(pairs):
    result = {"count": len(pairs)}
    for index, mode in enumerate(("A", "B")):
        runs = [pair[index] for pair in pairs]
        if not runs:
            continue
        totals = {k: sum(r[k] for r in runs) for k in ("open_empty", "open_armed", "masked_empty", "masked_armed")}
        result[mode] = {
            "callbacks": totals,
            "incoming_masked_pct": 100 * (totals["masked_empty"] + totals["masked_armed"]) / sum(totals.values()),
            "median_target_voluntary": median(r["target_voluntary"] for r in runs),
            "median_target_involuntary": median(r["target_involuntary"] for r in runs),
            "median_target_switches_per_second": median(
                (r["target_voluntary"] + r["target_involuntary"]) * 1e9 / r["elapsed_ns"] for r in runs),
        }
        if runs[0]["sched_load"] == "peer":
            result[mode]["median_peer_wakes"] = median(r["peer_wakes"] for r in runs)
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("input", type=Path)
    parser.add_argument("--workload", choices=("sum", "ldp"))
    parser.add_argument("--start-policy", choices=("cooldown", "paired"))
    parser.add_argument("--report-failures", action="store_true",
                        help="keep all scheduled trials and exclude pairs with an explicitly failed scheduler trace")
    args = parser.parse_args()
    runs = load_runs(args.input, allow_invalid_traces=args.report_failures)
    if args.report_failures:
        start = runs.get(1, {}).get("session")
        if (any(r["experiment"] != "sched" for r in runs.values()) or
                (start, len(runs)) not in ((9, 80), (97, 32))):
            parser.error("failure reporting needs the complete formal scheduler block")
        for row in runs.values():
            workload, iterations = schedule(row["run"] + 8)
            expected = 3 * iterations + 3 if workload == "sum" else 4 * iterations + 5
            count = row.get("verified_records", row.get("expected_records"))
            if (row["workload"], row["iterations"], count) != (workload, iterations, expected):
                parser.error(f"formal workload or record count differs on run {row['run']}")
    pairs = session_pairs(runs)
    selected = [r for r in runs.values() if (not args.workload or r.get("workload") == args.workload)
                and (not args.start_policy or r.get("start_policy") == args.start_policy)]
    if not selected:
        parser.error("no trials for the requested workload and start policy")
    if args.workload:
        pairs = [p for p in pairs if p[0].get("workload") == args.workload]
    elif len({r.get("workload") for r in selected}) > 1:
        parser.error("select one workload with --workload")
    if args.start_policy:
        pairs = [p for p in pairs if p[0].get("start_policy") == args.start_policy]
    same_ring = [p for p in pairs if p[0].get("ring_id") == p[1].get("ring_id")]
    profiles = [p for p in same_ring if matched(*p, compare_profiles=True)]
    output = {
        "all": by_order(pairs),
        "matched": by_order([p for p in same_ring if matched(*p)]),
        "matched_profiles": by_order(profiles),
    }
    if args.report_failures:
        failed = [r for r in selected if r.get("outcome") == "invalid_trace"]
        output["attempted_trials"] = len(selected)
        output["invalid_trials"] = [{k: r[k] for k in ("session", "run", "pair", "mode", "dropped", "failed_record")}
                                    for r in failed]
        output["excluded_pairs"] = sorted({r["pair"] for r in failed})
    if selected[0].get("experiment") == "drain":
        output["drain_activity"] = {"all": drain_activity(pairs), "matched_profiles": drain_activity(profiles)}
    if selected[0].get("experiment") == "sched":
        output["scheduler_activity"] = {"all": scheduler_activity(pairs), "matched_profiles": scheduler_activity(profiles)}
    print(json.dumps(output, indent=2))


if __name__ == "__main__":
    main()
