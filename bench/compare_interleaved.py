"""Analyze consecutive pairs from the opt-in IRQ benchmark."""

import argparse
import json
from pathlib import Path

from compare_batches import load_runs, matched, summarize


def session_pairs(runs):
    if len(runs) % 2 or sorted(runs) != list(range(1, len(runs) + 1)):
        raise ValueError("expected complete, consecutively numbered pairs")
    start = runs[1]["session"]
    if start < 1 or start % 2 == 0:
        raise ValueError("first run must begin on a session-pair boundary")

    pairs = []
    for index in range(1, len(runs) + 1, 2):
        first, second = runs[index], runs[index + 1]
        for row in (first, second):
            session = start + row["run"] - 1
            if row["session"] != session or row["mode"] != "ABBABAAB"[(session - 1) % 8]:
                raise ValueError(f"unexpected kernel session or mode for run {row['run']}")
            if row["pair"] != (index + 1) // 2:
                raise ValueError(f"unexpected pair number for run {row['run']}")
        if first["verified_records"] != second["verified_records"]:
            raise ValueError(f"workloads differ in pair {first['pair']}")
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


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("input", type=Path)
    args = parser.parse_args()
    pairs = session_pairs(load_runs(args.input))
    print(json.dumps({
        "all": by_order(pairs),
        "matched": by_order([p for p in pairs if matched(*p)]),
        "matched_profiles": by_order([p for p in pairs if matched(*p, compare_profiles=True)]),
    }, indent=2))


if __name__ == "__main__":
    main()
