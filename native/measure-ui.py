"""Measure an unpacked GazChess build with a disposable profile and no capture."""
import argparse
import json
import os
from pathlib import Path
import statistics
import subprocess
import tempfile
import time


def measure(app, full):
    with tempfile.TemporaryDirectory(prefix="gazchess-performance-") as work:
        report = Path(work) / "gazchess-performance.json"
        mode = "--measure-ui" if full else "--measure-ui-quick"
        env = os.environ.copy()
        env["GAZCHESS_MEASURE_START_NS"] = str(time.time_ns())
        subprocess.run([app, mode], cwd=work, env=env, check=True, timeout=160 if full else 90)
        if not report.is_file():
            raise RuntimeError("No report. Close other instances before measuring.")
        data = json.loads(report.read_bytes())
        if "error" in data:
            raise RuntimeError(data["error"])
        return data


def distribution(numbers, higher=False):
    numbers = list(numbers)
    if not numbers:
        return None
    worst = min if higher else max
    return {"n": len(numbers), "median": statistics.median(numbers), "worst": worst(numbers)}


def summarize(rows):
    animations = [r["animation"] for r in rows if r["animation"] is not None]
    return {
        "first_launch_ms": rows[0]["widget_ms_from_spawn"],
        "repeat_launch_ms": distribution(r["widget_ms_from_spawn"] for r in rows[1:]),
        "first_settings_ms": distribution(r["settings_ms"][0] for r in rows),
        "repeat_settings_ms": distribution(x for r in rows for x in r["settings_ms"][1:]),
        "theme_ms": distribution(x for r in rows for x in r["theme_ms"]),
        "animation_fps": distribution((a["fps"] for a in animations), higher=True),
        "frame_p95_ms": distribution(a["p95_ms"] for a in animations),
        "max_frame_ms": max((a["max_ms"] for a in animations), default=None),
        "idle_rss_mib": distribution(r["idle"]["rss_end_bytes"] / 2**20 for r in rows if r["idle"]),
        "idle_cpu_percent": distribution(r["idle"]["cpu_percent_of_machine"] for r in rows if r["idle"]),
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("executable", type=Path)
    parser.add_argument("--runs", type=int, default=3)
    parser.add_argument("--idle-runs", type=int, default=1, help="includes 60s idle per measured run")
    parser.add_argument("--out", type=Path, help="new file for summary and raw measurements")
    args = parser.parse_args()
    if args.runs < 1 or not 0 <= args.idle_runs <= args.runs:
        parser.error("use 1 or more runs and 0 <= idle-runs <= runs")
    app = args.executable.resolve(strict=True)
    rows = [measure(app, i < args.idle_runs) for i in range(args.runs)]
    summary = summarize(rows)
    print(json.dumps(summary, indent=2))
    if args.out:
        with args.out.open("x", encoding="utf-8") as out:
            json.dump({"summary": summary, "runs": rows}, out, indent=2)
            out.write("\n")


if __name__ == "__main__":
    main()
