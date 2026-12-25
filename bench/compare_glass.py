"""Compare the same release-mode glass tests on both sides of a pull request."""

import json
import os
from pathlib import Path
import re
import shutil
from statistics import median
import subprocess
import tempfile


def build(root, dest):
    output = subprocess.check_output(
        ["cargo", "test", "--locked", "--release", "-p", "oxmotion-raster",
         "--test", "glass", "--no-run", "--message-format=json"],
        cwd=root, text=True,
    )
    binaries = [json.loads(line) for line in output.splitlines()]
    binary, = [b["executable"] for b in binaries if b.get("executable")
               and b["target"]["name"] == "glass"]
    shutil.copy2(binary, dest)


def measure(exe):
    output = subprocess.check_output(
        [exe, "--ignored", "--nocapture", "--test-threads=1"], text=True,
    )
    results = re.findall(r"\.\.\. ([^,]+), \d+ frames, ([\d.]+) ms/frame", output)
    if len(results) != 2:
        raise RuntimeError(output)
    return {scene: float(ms) for scene, ms in results}


def compare(base, current):
    measure(base)
    measure(current)
    runs = {base: [], current: []}
    for exe in (base, current, current, base, current, base, base, current):
        runs[exe].append(measure(exe))
    with open(os.environ["GITHUB_STEP_SUMMARY"], "a", encoding="utf8") as summary:
        print("| Glass scene | Base ms/frame | PR ms/frame | Change |", file=summary)
        print("|---|---|---|---|", file=summary)
        for name in runs[base][0]:
            before, after = ([r[name] for r in runs[key]] for key in (base, current))
            change = 100 * (median(after) / median(before) - 1)
            print(name, before, after, f"{change:+.1f}%")
            print(f"| {name} | {median(before):.2f} | {median(after):.2f} | {change:+.1f}% |",
                  file=summary)
            if change > 10 and min(after) > max(before):
                print(f"::warning::{name} took {change:.1f}% longer on this runner")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as temp:
        folder = Path(temp)
        base = folder / "base"
        subprocess.run(["git", "worktree", "add", "--detach", base, "HEAD^1"], check=True)
        test = Path("crates/oxmotion-raster/tests/glass.rs")
        shutil.copy2(test, base / test)
        build(base, folder / "before")
        build(Path.cwd(), folder / "after")
        compare(folder / "before", folder / "after")
