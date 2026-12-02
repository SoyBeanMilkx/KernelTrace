"""Compare the two standalone compiler builds across A1, B and A2 installations."""

import argparse
import json
from pathlib import Path

from compare_batches import load_runs, matched
from compare_interleaved import pair_summary


def load_block(path, name):
    runs = load_runs(path)
    if sorted(runs) != list(range(1, 21)):
        raise ValueError(f"{path}: incomplete {name} block")
    for i, row in runs.items():
        workload = ("sum", "ldp", "ldp", "sum")[(i - 1) % 4]
        expected = 6000003 if workload == "sum" else 6000005
        if (row["experiment"] != "codegen" or row["block"] != name or row["mode"] != name[0]
                or row["session"] != 8 + i + (28 if name == "B2" else 0)
                or row["pair"] != i + (20 if name in ("B2", "A2") else 0)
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


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for block in ("A1", "B1", "B2", "A2"):
        parser.add_argument(block, type=Path)
    args = parser.parse_args()
    a1, b1, b2, a2 = (load_block(getattr(args, name), name) for name in ("A1", "B1", "B2", "A2"))
    pairs = [(a1[i], b1[i]) for i in range(1, 21)] + [(a2[i], b2[i]) for i in range(1, 21)]
    output = {}
    for workload in ("sum", "ldp"):
        sample = [p for p in pairs if p[0]["workload"] == workload]
        same_ring = [p for p in sample if p[0]["ring_id"] == p[1]["ring_id"]]
        output[workload] = {
            "all": grouped(sample),
            "matched_profiles": grouped([p for p in same_ring if matched(*p, compare_profiles=True)]),
            "matched_1075": grouped([p for p in same_ring if matched(*p)]),
            "different_ring_pairs": [a["pair"] for a, b_run in sample if a["ring_id"] != b_run["ring_id"]],
        }
    print(json.dumps(output, indent=2))


if __name__ == "__main__":
    main()
