"""Check the SIGIL Windows release measurements. Fail on missing or partial runs."""
import argparse
import json
import math
from pathlib import Path
import re


def check(logs):
    def rows(name, pattern, count):
        found = re.findall("^" + pattern, logs[name], re.MULTILINE)
        if len(found) != count:
            raise ValueError(f"{name}: expected {count} rows for {pattern}, got {len(found)}")
        return found

    def bound(items, limit, label):
        if max(map(int, items)) > limit:
            raise ValueError(f"{label} exceeded {limit}")

    for skew in ("false", "true"):
        for mode in ("warm", "unbuffered"):
            bound(rows("disk", f"disk skew={skew} mode={mode} .* load_us=(\\d+)", 5),
                  2_000_000, "load")
        rows("warm-new", f"100000 rows, .* skew {skew},", 5)
    for name, limit in [("find", 10000), ("labels", 10000), ("select", 100000), ("write 100", 1000000)]:
        samples = rows("warm-new", name + r": ns .* p95=(\d+).* allocations=(\d+) ", 10)
        bound([s[0] for s in samples], limit, name)
        if name in ("find", "labels"):
            bound([s[1] for s in samples], 0, "typed read allocations")
    bound(rows("inspection", r"100k registrations, .* p95 (\d+) ns", 1), 16_000_000, "inspect")
    for i in range(1, 6):
        for steady, live, peak in rows("pins", f"pinned={i} steady=(\\d+) live=(\\d+) peak=(\\d+)", 5):
            if int(steady) <= 0 or not int(steady) < int(live) <= int(peak):
                raise ValueError("inconsistent allocator counters")
            if i == 1 and int(peak) > 2 * int(steady):
                raise ValueError("one retained generation exceeded 2x steady memory")
    rows("pins", r"released live=\d+", 5)
    for i in range(10):
        rows("bulk-after", f"bulk pass={i} edits=50040 submit_us=\\d+", 5)
    rows("bulk-after", r"sustained edits=500400 including_retries_us=\d+", 5)
    rows("bulk-after", r"import edits=50040 preview_us=\d+ total_us=\d+", 10)
    for sample in rows("studio-draw", r"STUDIO_DRAW_MS (.+)", 5):
        for op in ("Undo", "Redo"):
            values = json.loads(sample)[op]
            if len(values) != 12 or not all(math.isfinite(v) and v > 0 for v in values):
                raise ValueError("invalid Studio timings")
    rows("studio-draw", "STUDIO_OK ", 5)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("logs", nargs="?", type=Path,
                        default=Path(__file__).parent / "release" / "qualification")
    args = parser.parse_args()
    logs = {p.stem: p.read_text(encoding="utf-8") for p in args.logs.glob("*.txt")}
    check(logs)
    for name, pattern, wrong in [
        ("disk", r"load_us=\d+", "load_us=2000001"),
        ("warm-new", r"allocations=0 ", "allocations=1 "),
        ("warm-new", r"p95=\d+", "p95=1000001"),
        ("inspection", r"p95 \d+ ns", "p95 16000001 ns"),
        ("pins", r"peak=\d+", "peak=999999999999"),
        ("bulk-after", r"edits=500400", "edits=500399"),
        ("studio-draw", "STUDIO_OK", "STUDIO_MISSING"),
    ]:
        try:
            check({**logs, name: re.sub(pattern, wrong, logs[name], count=1)})
        except ValueError:
            continue
        raise RuntimeError(f"undetected negative control {name}: {wrong}")
    print("BUDGETS_OK 7 negative controls refused")
