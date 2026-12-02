"""Compare same-numbered runs of the Meizu 21 Pro benchmark."""

import argparse
import json
import random
from pathlib import Path
from statistics import median, quantiles


def load_runs(path, *, allow_invalid_traces=False):
    runs = {}
    for line in path.read_text().splitlines():
        row = json.loads(line)
        index = row["run"]
        if row.get("outcome") == "invalid_trace":
            valid = allow_invalid_traces and row["dropped"] > 0 and "verified_records" not in row
        elif "outcome" not in row:
            valid = row["dropped"] == 0 and row["verified_records"] > 0
        else:
            valid = False
        if index in runs or not valid:
            raise ValueError(f"{path}: invalid or duplicate run {index}")
        runs[index] = row
    if not runs:
        raise ValueError(f"{path}: no runs")
    return runs


def clock_summary(ticks):
    total = sum(ticks.values())
    if total <= 0:
        raise ValueError("missing frequency residency measurements")
    mean = sum(int(khz) * count for khz, count in ticks.items()) / total
    return ticks.get("1075200", 0) / total, mean


def profile_distance(first, second):
    first_total = sum(first.values())
    second_total = sum(second.values())
    differences = (abs(first.get(khz, 0) / first_total - second.get(khz, 0) / second_total)
                   for khz in first.keys() | second.keys())
    return sum(differences) / 2


def matched(a, b, compare_profiles=False):
    if any(a["thermal_status"] + b["thermal_status"]):
        return False
    if abs(a["soc_c"][0] - b["soc_c"][0]) > 2 or abs(a["skin_c"][0] - b["skin_c"][0]) > 1:
        return False
    for policy in ("policy2_ticks", "policy5_ticks"):
        a_share, a_khz = clock_summary(a[policy])
        b_share, b_khz = clock_summary(b[policy])
        if abs(b_khz / a_khz - 1) > 0.02:
            return False
        if compare_profiles:
            if profile_distance(a[policy], b[policy]) > 0.10:
                return False
        elif min(a_share, b_share) < 0.95:
            return False
    return True


def summarize(pairs):
    if not pairs:
        return {"count": 0}
    a_times = [a["elapsed_ns"] / a["verified_records"] for a, b in pairs]
    b_times = [b["elapsed_ns"] / b["verified_records"] for a, b in pairs]
    changes = [100 * (b / a - 1) for a, b in zip(a_times, b_times)]
    rng = random.Random(20261202)
    boot = [median(rng.choices(changes, k=len(changes))) for _ in range(20000)]
    percentiles = quantiles(boot, n=40, method="inclusive")
    return {
        "count": len(pairs),
        "runs": [a["run"] for a, b in pairs],
        "reference_median_ns": median(a_times),
        "candidate_median_ns": median(b_times),
        "paired_median_ns_change": median(b - a for a, b in zip(a_times, b_times)),
        "paired_median_pct_change": median(changes),
        "bootstrap_95pct_interval": [percentiles[0], percentiles[-1]],
        "candidate_faster_count": sum(b < a for a, b in zip(a_times, b_times)),
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("reference", type=Path)
    parser.add_argument("candidate", type=Path)
    parser.add_argument("--profiles", action="store_true",
                        help="also compare runs with matching frequency distributions")
    args = parser.parse_args()
    reference = load_runs(args.reference)
    candidate = load_runs(args.candidate)
    if reference.keys() != candidate.keys():
        parser.error("batches must contain the same run numbers")
    pairs = [(reference[i], candidate[i]) for i in sorted(reference)]
    for a, b in pairs:
        if a["verified_records"] != b["verified_records"]:
            parser.error(f"workloads differ in run {a['run']}")
    result = {"all": summarize(pairs), "matched": summarize([p for p in pairs if matched(*p)])}
    if args.profiles:
        result["matched_profiles"] = summarize([p for p in pairs if matched(*p, compare_profiles=True)])
    print(json.dumps(result, indent=2))


if __name__ == "__main__":
    main()
