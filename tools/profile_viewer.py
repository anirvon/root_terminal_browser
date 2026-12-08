"""Measure the release viewer in a Linux pseudoterminal. Print one JSON record per observation."""

import argparse
import fcntl
import json
import os
from pathlib import Path
import pty
import select
import struct
import subprocess
import sys
import tempfile
import termios
import time


PROJECT = Path(__file__).resolve().parents[1]
CLOCK_TICKS = os.sysconf("SC_CLK_TCK")
DOWN = b"\x1b[B"


def make_fixture(path):
    import numpy as np
    import uproot

    rng = np.random.default_rng(1729)
    with uproot.create(path) as root:
        root.mkdir("folder")
        root["spectrum"] = np.histogram(rng.normal(size=8192), bins=40)
        tree = root.mktree("events", {"energy": "float64"})
        for _ in range(16):
            tree.extend({"energy": rng.normal(size=65536)})
        root["response"] = (rng.random((1024, 1024)), np.arange(1025), np.arange(1025))


def processes(pid):
    """Read proportional resident memory and CPU ticks for the viewer and its children."""
    rows = []
    pending = [pid]
    while pending:
        current = pending.pop()
        proc = Path("/proc") / str(current)
        try:
            for task in (proc / "task").iterdir():
                try:
                    pending.extend(int(child) for child in (task / "children").read_text().split())
                except (FileNotFoundError, ProcessLookupError):
                    continue
            stat = (proc / "stat").read_text().rsplit(")", 1)[1].split()
            with (proc / "smaps_rollup").open() as stream:
                pss = next(int(line.split()[1]) for line in stream if line.startswith("Pss:"))
            rows.append((current, pss, sum(map(int, stat[11:15])), int(stat[17])))
        except (FileNotFoundError, ProcessLookupError, StopIteration):
            pass  # A short-lived child can exit between reads.
    return rows


def record(run, step, **values):
    print(json.dumps(dict(run=run, step=step, **values)), flush=True)


def acquire_terminal():
    os.setsid()
    fcntl.ioctl(0, termios.TIOCSCTTY, 0)


def session(binary, path, folder, run, idle, exports):
    master, slave = pty.openpty()
    fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", 28, 104, 0, 0))
    env = dict(os.environ, TERM="xterm-256color", COLORTERM="truecolor", HOME=str(folder))
    env.pop("NO_COLOR", None)
    started = time.monotonic()
    try:
        proc = subprocess.Popen([binary, path], stdin=slave, stdout=slave, stderr=slave, env=env, preexec_fn=acquire_terminal)
    finally:
        os.close(slave)

    mode = "export" if exports else "browse"

    def phase(step, marker, keys=b"", start=None):
        ticks_before = sum(row[2] for row in processes(proc.pid)) if start is None else 0
        start = time.monotonic() if start is None else start
        if keys:
            os.write(master, keys)
        output = bytearray()
        peak = 0
        next_sample = 0
        deadline = start + 90
        while marker not in output:
            now = time.monotonic()
            if now > deadline or proc.poll() is not None:
                raise RuntimeError(f"{step}: {bytes(output[-2500:])!r}")
            if now >= next_sample:
                rows = processes(proc.pid)
                peak = max(peak, sum(row[1] for row in rows))
                next_sample = now + 0.020
            ready, _, _ = select.select([master], [], [], max(0, next_sample - time.monotonic()))
            if ready:
                output.extend(os.read(master, 65536))
        elapsed = time.monotonic() - start
        rows = processes(proc.pid)
        pss = sum(row[1] for row in rows)
        peak = max(peak, pss)
        viewer = next(row[1] for row in rows if row[0] == proc.pid)
        cpu_ms = 1000 * (sum(row[2] for row in rows) - ticks_before) / CLOCK_TICKS
        record(run, step, mode=mode, elapsed_ms=round(elapsed * 1000, 1), cpu_ms=round(cpu_ms), pss_mib=round(pss / 1024, 2),
               peak_mib=round(max(pss, peak) / 1024, 2), rust_mib=round(viewer / 1024, 2), threads=sum(row[3] for row in rows))

    try:
        phase("listing", b"0 objects", start=started)
        before = processes(proc.pid)
        t0 = time.monotonic()
        time.sleep(idle)
        after = processes(proc.pid)
        wall = time.monotonic() - t0
        cpu = (sum(row[2] for row in after) - sum(row[2] for row in before)) / CLOCK_TICKS
        record(run, "idle", mode=mode, wall_s=round(wall, 3), cpu_s=cpu, cpu_pct=round(100 * cpu / wall, 3))
        phase("TH1D", b"Underflow", DOWN)
        if exports:
            phase("terminal prompt", b"Terminal PNG directory", b"s")
            phase("terminal PNG", b"spectrum-terminal.png", b"\r")
            phase("canvas prompt", b"ROOT PNG directory", b"s\t")
            phase("ROOT PNG", b"spectrum.png", b"\r")
            for name in ["spectrum-terminal.png", "spectrum.png"]:
                with (folder / name).open("rb") as png:
                    if png.read(8) != b"\x89PNG\r\n\x1a\n":
                        raise RuntimeError(f"Invalid PNG file: {name}")
        else:
            phase("tree", b"1 branch", DOWN)
            phase("branch histogram", b"Values 1048576", DOWN)
            phase("dense TH2D", b"1024x1024 bins", DOWN)
            phase("TH2D stats toggle", b"1024x1024 bins", b"i")
            phase("return to directory", b"0 objects", b"\x1b[H")
        os.write(master, b"q")
        if proc.wait(timeout=5):
            raise RuntimeError("Viewer returned an error on exit.")
    finally:
        if proc.poll() is None:
            proc.kill()
            proc.wait()
        os.close(master)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, default=PROJECT / "target/release/root-browser")
    parser.add_argument("--runs", type=int, default=5)
    parser.add_argument("--idle", type=float, default=2, help="Idle measurement in seconds per session")
    parser.add_argument("--exports", action="store_true", help="Use separate sessions to measure both PNG exporters")
    parser.add_argument("--fixture", type=Path, help=argparse.SUPPRESS)
    args = parser.parse_args()
    if args.fixture:
        make_fixture(args.fixture)
        return
    if args.runs < 1 or args.idle <= 0:
        parser.error("Use a positive run count and idle time.")
    with tempfile.TemporaryDirectory(prefix="root-viewer-profile-") as directory:
        folder = Path(directory)
        fixture = folder / "profile.root"
        # Keep the fixture generator and its numerical libraries out of the memory samples.
        subprocess.run([sys.executable, __file__, "--fixture", fixture], check=True)
        record(0, "fixture", bytes=fixture.stat().st_size, clock_ticks_per_second=CLOCK_TICKS)
        for run in range(1, args.runs + 1):
            session(args.binary.resolve(), fixture, folder, run, args.idle, False)
            if args.exports:
                export_dir = folder / f"export-{run}"
                export_dir.mkdir()
                session(args.binary.resolve(), fixture, export_dir, run, args.idle, True)


if __name__ == "__main__":
    main()
