"""Timing boundaries and aggregation for the Viu benchmark."""

import itertools
import math
import statistics

MIB = 1024**2


def distance(a, b):
    return max(abs(x - y) for x, y in zip(a, b, strict=True))


def latency(samples, baseline):
    # Work backwards from the final frame to avoid assuming the same shadow,
    # gamma or fade curve for the two renderers.
    _, photo, blur = samples[-1]
    if baseline is not None and distance(blur, baseline[1]) < 30:
        raise RuntimeError("The backdrop did not change")
    if baseline is None:
        # A grey loading label or initial window clear is not the first image.
        first = next(t for t, p, _ in samples if p[0] - p[2] >= 30)
    else:
        first = next(t for t, p, _ in samples if distance(p, baseline[0]) >= 12)
    complete = samples[-1][0]
    for t, p, b in reversed(samples):
        if distance(p, photo) > 8 or distance(b, blur) > 8:
            break
        complete = t
    return {"visible_ms": first, "complete_ms": complete}


def distribution(values):
    data = sorted(values)
    return {
        "n": len(data),
        "median": statistics.median(data),
        "p95": data[math.ceil(len(data) * 0.95) - 1],
        "p99": data[math.ceil(len(data) * 0.99) - 1],
    }


def summarize(runs, binary):
    result = {"binary_mib": binary.stat().st_size / MIB}
    for metric in ("idle_cpu_pct", "idle_rss_mib", "peak_rss_mib", "peak_vram_mib"):
        values = [run[metric] for run in runs if run[metric] is not None]
        result[metric] = distribution(values) if values else None
    for metric in ("visible_ms", "complete_ms"):
        result[f"startup_{metric}"] = distribution(
            run["startup"][metric] for run in runs
        )
        for visit in ("first", "repeat"):
            result[f"nav_{visit}_{metric}"] = distribution(
                sample[metric] for run in runs for sample in run[visit]
            )
    for action in ("zoom", "pan"):
        intervals = []
        for run in runs:
            stamps = run[action]["changes_ms"]
            intervals.extend(b - a for a, b in itertools.pairwise(stamps))
        result[f"{action}_interval_ms"] = distribution(intervals)
        result[f"{action}_changes_per_sec"] = distribution(
            len(run[action]["changes_ms"]) / run[action]["seconds"] for run in runs
        )
    return result
