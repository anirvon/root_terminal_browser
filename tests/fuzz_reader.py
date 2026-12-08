"""Feed random ROOT file contents and read requests to the production Python reader."""

import argparse
import json
import os
from pathlib import Path
import random
import subprocess
import sys
import tempfile

from input_integrity import unchanged_input
from terminal_views import PROJECT, make_fixture


def mutate(data, rng):
    start = rng.randrange(len(data))
    count = rng.randint(1, 64)
    kind = rng.randrange(6)
    if kind == 0:
        return rng.randbytes(rng.randrange(4097))
    if kind == 1:
        return data[:start]
    if kind == 2:
        return data[:start] + rng.randbytes(count) + data[start:]
    if kind == 3:
        return data[:start] + data[start + count:]
    result = bytearray(data)
    if kind == 4:
        for _ in range(count):
            result[rng.randrange(len(data))] ^= 1 << rng.randrange(8)
    else:
        count = min(count, len(data) - start)
        result[start:start + count] = rng.randbytes(count)
    return bytes(result)


def requests(rng):
    cases = [("plot", ["first;1"]), ("plot", ["response;1"]), ("list", ["events;1"]), ("plot", ["events;1", 0])]
    parts = ["first;1", "events;1", "spectra;1", "", "absent;23", "測定", 0, -2, 999, None, {}]
    for _ in range(24):
        path = rng.choices(parts, k=rng.randrange(5))
        cases.append((rng.choice(["list", "plot"]), path))
    return [{"op": op, "path": path} for op, path in cases]


def check_reply(reply):
    if "error" in reply:
        assert isinstance(reply["error"], str) and reply["error"] and "MemoryError" not in reply["error"], reply
    elif "nodes" in reply:
        assert isinstance(reply["nodes"], list) and all("key" in node and "kind" in node for node in reply["nodes"]), reply
    elif "histogram" in reply:
        hist = reply["histogram"]
        assert len(hist["edges"]) == len(hist["values"]) + 1, hist
    else:
        plane = reply["heatmap"]
        assert len(plane["values"]) == (len(plane["x_edges"]) - 1) * (len(plane["y_edges"]) - 1), plane


def run_case(path, data, commands, pristine=False):
    path.write_bytes(data)
    env = {**os.environ, "OPENBLAS_NUM_THREADS": "1", "OMP_NUM_THREADS": "1", "PYTHONFAULTHANDLER": "1"}
    cmd = ["prlimit", "--as=2147483648", "--cpu=25", "--fsize=16777216", "--core=0", "--", sys.executable, PROJECT / "src/root_reader.py", path]
    with unchanged_input(path), tempfile.TemporaryFile() as out, tempfile.TemporaryFile() as err:
        run = subprocess.run(cmd, input=b"".join(json.dumps(item).encode() + b"\n" for item in commands),
                             stdout=out, stderr=err, cwd=path.parent, env=env, timeout=45)
        out.seek(0)
        err.seek(0)
        diagnostic = err.read().decode(errors="replace")
        assert run.returncode in (0, 1) and "Traceback (most recent call last)" not in diagnostic, (run.returncode, diagnostic)
        replies = [json.loads(line) for line in out]
        assert replies, diagnostic
        for reply in replies:
            check_reply(reply)
        if run.returncode == 1:
            assert not pristine and len(replies) == 1 and "error" in replies[0], replies[0]
        else:
            assert "nodes" in replies[0] and len(replies) == len(commands) + 1, (len(replies), replies[0])
            if pristine:
                assert replies[1]["histogram"]["values"] == [1., 3., 5., 7., 9.]
                assert replies[2]["heatmap"]["entries"] == 276 and len(replies[3]["nodes"]) == 2
                assert replies[4]["histogram"]["finite"] == 50


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--seed", type=int, default=1729)
    parser.add_argument("--files", type=int, default=100)
    parser.add_argument("--replay", type=Path, help="Read input.root and requests.json from a saved failure directory.")
    args = parser.parse_args()
    if args.files < 1:
        parser.error("--files must be positive")
    with tempfile.TemporaryDirectory() as temp:
        folder = Path(temp)
        fixture = folder / "fixture.root"
        make_fixture(fixture)
        original = fixture.read_bytes()
        path = folder / "input.root"
        rng = random.Random(args.seed)
        run_case(path, original, requests(rng), pristine=True)
        if args.replay:
            run_case(path, (args.replay / "input.root").read_bytes(), json.loads((args.replay / "requests.json").read_text()))
            return
        for index in range(args.files):
            data, commands = mutate(original, rng), requests(rng)
            try:
                run_case(path, data, commands)
            except Exception:
                artifacts = PROJECT / "test-artifacts"
                artifacts.mkdir(exist_ok=True)
                report = Path(tempfile.mkdtemp(prefix=f"reader-{args.seed}-{index}-", dir=artifacts))
                (report / "input.root").write_bytes(data)
                (report / "requests.json").write_text(json.dumps(commands, indent=2))
                print(f"Saved the original failing input and requests in {report}", flush=True)
                raise
    print(f"Reader fuzz checks passed ({args.files} files, seed {args.seed}).")


if __name__ == "__main__":
    main()
