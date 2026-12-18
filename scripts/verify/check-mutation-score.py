#!/usr/bin/env python3
"""Gate on a cargo-mutants summary line.

cargo-mutants has no --minimum-success-rate flag (v27), so the weekly
mutation workflow parses the run summary instead:

    157 mutants tested in 23m: 69 caught, 46 missed, 40 unviable, 2 timeouts

Score = caught / (caught + missed + timeouts)  (unviable excluded, as in
cargo-mutants' own success-rate reporting). Exits 1 below the threshold
(default 80%, spec section 11).

Usage: check-mutation-score.py <mutants.log> [threshold-percent]
"""

import re
import sys

SUMMARY_RE = re.compile(r"(\d+) mutants tested in ([^\n:]*)")
COUNT_RE = {
    label: re.compile(r"(\d+) " + label + r"\b") for label in ("caught", "missed", "unviable", "timeouts")
}


def main() -> int:
    if len(sys.argv) < 2:
        print("usage: check-mutation-score.py <mutants.log> [threshold-percent]")
        return 2
    log_path = sys.argv[1]
    threshold = float(sys.argv[2]) if len(sys.argv) > 2 else 80.0

    raw = open(log_path, "rb").read()
    summary_line = None
    # Tee-Object logs are UTF-16LE; CI redirects are UTF-8. Try both.
    for encoding in ("utf-8", "utf-16"):
        for line in raw.decode(encoding, errors="replace").splitlines():
            if SUMMARY_RE.search(line):
                summary_line = line
        if summary_line:
            break
    if not summary_line:
        print(f"ERROR: no mutants summary line found in {log_path}")
        return 2

    counts = {}
    for label, regex in COUNT_RE.items():
        m = regex.search(summary_line)
        counts[label] = int(m.group(1)) if m else 0
    caught = counts["caught"]
    missed = counts["missed"]
    unviable = counts["unviable"]
    timeouts = counts["timeouts"]
    denominator = caught + missed + timeouts
    if denominator == 0:
        print("ERROR: mutation denominator is zero (no viable mutants)")
        return 2

    score = 100.0 * caught / denominator
    print(
        f"mutation score: {caught} caught / {denominator} viable "
        f"({missed} missed, {timeouts} timeouts, {unviable} unviable) "
        f"= {score:.2f}% (threshold {threshold:.0f}%)"
    )
    if score < threshold:
        print(f"FAIL: mutation score {score:.2f}% < {threshold:.0f}%")
        return 1
    print("PASS: mutation score meets threshold")
    return 0


if __name__ == "__main__":
    sys.exit(main())
