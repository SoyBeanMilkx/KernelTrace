"""Compare standalone compiler or release builds in counterbalanced installation blocks."""

import argparse
import json
from pathlib import Path

from compare_batches import load_runs, matched
from compare_interleaved import pair_summary
from run_regs_ab import CODEGEN_OFFSETS, release_artifacts


def load_block(path, name, experiment="codegen"):
    runs = load_runs(path)
    session_offset, pair_offset = CODEGEN_OFFSETS[name]
    if experiment == "release":
        session_offset = 0
    if sorted(runs) != list(range(1, 21)):
        raise ValueError(f"{path}: incomplete {name} block")
    for i, row in runs.items():
        workload = ("sum", "ldp", "ldp", "sum")[(i - 1) % 4]
        expected = 6000003 if workload == "sum" else 6000005
        if experiment == "release":
            if (row.get("kernel_marker") != f"ref-{name[0]}01" or
                    row.get("cli_sha256") != release_artifacts()[name[0]]["cli_sha256"]):
                raise ValueError(f"{path}: release package or CLI mismatch on run {i}")
        if (row["experiment"] != experiment or row["block"] != name or row["mode"] != name[0]
                or row["session"] != 8 + i + session_offset
                or row["pair"] != i + pair_offset
                or row["workload"] != workload or row["verified_records"] != expected
                or row["start_policy"] != "paired" or not 0 <= row["ring_id"] < 16):
            raise ValueError(f"{path}: unexpected identity or workload on run {i}")
    return runs


def grouped(pairs):
    return {
        "both": pair_summary(pairs),
        "A1_then_B": pair_summary([p for p in pairs if p[0]["block"] == "A1"]),
        "B_then_A2": pair_summary([p for p in pairs if p[0]["block"] == "A2"]),
    }


def report(sample, summarize, experiment="codegen"):
    same_ring = [p for p in sample if p[0]["ring_id"] == p[1]["ring_id"]]
    result = {
        "all": summarize(sample),
        "matched_profiles": summarize([p for p in same_ring if matched(*p, compare_profiles=True)]),
        "matched_1075": summarize([p for p in same_ring if matched(*p)]),
        "different_ring_pairs": [a["pair"] for a, b in sample if a["ring_id"] != b["ring_id"]],
    }

    if experiment == "release":
        # Logical ring IDs are assigned afresh on each production module load.
        result["matched_physical_cpus"] = summarize([p for p in sample if matched(*p, compare_profiles=True)])
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--experiment", choices=("codegen", "release"), default="codegen")
    for block in ("A1", "B1", "B2", "A2"):
        parser.add_argument(block, type=Path)
    parser.add_argument("--repeat", nargs=2, type=Path, metavar=("A3", "B3"))
    args = parser.parse_args()
    a1, b1, b2, a2 = (load_block(getattr(args, name), name, args.experiment) for name in ("A1", "B1", "B2", "A2"))
    pairs = [(a1[i], b1[i]) for i in range(1, 21)] + [(a2[i], b2[i]) for i in range(1, 21)]
    repeat = []
    if args.repeat:
        a3, b3 = (load_block(path, name, args.experiment) for path, name in zip(args.repeat, ("A3", "B3")))
        repeat = [(a3[i], b3[i]) for i in range(1, 21)]
    output = {}
    for workload in ("sum", "ldp"):
        sample = [p for p in pairs if p[0]["workload"] == workload]
        output[workload] = report(sample, grouped, args.experiment)
        if repeat:
            output[workload]["A3_then_B3"] = report([p for p in repeat if p[0]["workload"] == workload], pair_summary, args.experiment)
    print(json.dumps(output, indent=2))


if __name__ == "__main__":
    main()
