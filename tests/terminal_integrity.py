"""Check the ROOT input during a full viewer session and a failed open."""

from pathlib import Path
import fcntl
import os
import pty
import select
import signal
import struct
import subprocess
import sys
import tempfile
import termios
import time

from input_integrity import unchanged_input
from terminal_views import PROJECT, make_fixture, viewer_session


def read_until(master, marker):
    output = bytearray()
    deadline = time.monotonic() + 15
    while marker not in output:
        remaining = deadline - time.monotonic()
        assert remaining > 0 and select.select([master], [], [], remaining)[0], (marker, output[-800:])
        output.extend(os.read(master, 65536))
    return output


def check_reader_startup(root, path):
    # Trace actual import searches in an empty launch directory. Keep the interpreter wrapper and log outside it.
    wrapper = root / "trace-python"
    wrapper.write_text('#!/bin/sh\nif [ -n "$START_GATE" ]; then read -r ready < "$START_GATE" || exit 1; fi\n'
                       'exec "$TRACE_PYTHON" -vv "$@" 2>"$IMPORT_LOG"\n')
    wrapper.chmod(0o700)
    libraries = root / "libraries"
    libraries.mkdir()
    invalid = root / "invalid.root"
    invalid.write_bytes(b"root")
    gate = root / "start.fifo"
    os.mkfifo(gate)
    for case in ("default", "paths", "removed", "error", "interrupt", "loading_hangup", "hangup"):
        launch = root / case
        launch.mkdir()
        trace = root / (case + ".log")
        env = {**os.environ, "TRACE_PYTHON": sys.executable, "ROOT_BROWSER_PYTHON": str(wrapper), "IMPORT_LOG": str(trace)}
        env.pop("PYTHONPATH", None)
        if case in ("paths", "removed"):
            alias = root / (case + "-alias")
            alias.symlink_to(launch, target_is_directory=True)
            env["PYTHONPATH"] = os.pathsep.join(["", ".", "./", str(launch), str(alias), str(libraries) if case == "removed" else "../libraries", ""])
        delayed = case in ("paths", "error", "interrupt", "loading_hangup")
        env["START_GATE"] = str(gate) if delayed else ""

        def attach_terminal():
            os.setsid()
            if case not in ("loading_hangup", "hangup"):
                fcntl.ioctl(0, termios.TIOCSCTTY, 0)
            if case == "removed":
                launch.rmdir()

        master, slave = pty.openpty()
        gate_fd = os.open(gate, os.O_RDWR | os.O_NONBLOCK)
        try:
            fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", 28, 104, 0, 0))
            args = [PROJECT / "target/release/root-browser", invalid if case == "error" else path]
            with subprocess.Popen(args, cwd=launch, env=env, stdin=slave, stdout=slave, stderr=slave, preexec_fn=attach_terminal) as viewer:
                try:
                    if case in ("loading_hangup", "hangup"):
                        # The viewer has a pty but no controlling terminal. Closing the master sends it no SIGHUP.
                        read_until(master, b"Opening ROOT file..." if delayed else b"Underflow")
                        children = Path(f"/proc/{viewer.pid}/task/{viewer.pid}/children").read_text().split()
                        assert children
                        os.close(master)
                        master = None
                        viewer.wait(timeout=2)
                        assert all(not Path(f"/proc/{pid}").exists() for pid in children)
                        continue
                    if delayed:
                        assert read_until(master, b"Opening ROOT file...").endswith(b"Opening ROOT file...")
                        if case == "interrupt":
                            viewer.send_signal(signal.SIGINT)
                        else:
                            os.write(gate_fd, b"ready\n")
                    marker = {"error": b"Not a readable ROOT file", "interrupt": b"\r\x1b[2K"}.get(case, b"Underflow")
                    output = read_until(master, marker)
                    if delayed:
                        assert output.startswith(b"\r\x1b[2K"), output[:100]
                    if case not in ("error", "interrupt"):
                        os.write(master, b"q")
                    assert viewer.wait(timeout=5) == int(case == "error"), case
                finally:
                    if viewer.poll() is None:
                        viewer.kill()
                        viewer.wait(timeout=5)
        finally:
            os.close(gate_fd)
            if master is not None:
                os.close(master)
            os.close(slave)
        if case in ("default", "paths", "removed"):
            attempts = trace.read_text(errors="replace").splitlines()
            assert any("json/__init__.py" in line or "json/__pycache__/__init__." in line for line in attempts)
            search_dirs = {Path(line[len("# trying "):]).parent.resolve() for line in attempts if line.startswith("# trying ") and line.endswith("/json.py")}
            assert launch not in search_dirs, case
            if case in ("paths", "removed"):
                assert libraries in search_dirs, case


def exercise(folder, mode, quit_key):
    path = folder / "original.ROOT"
    make_fixture(path)
    path.chmod(mode)
    alias = folder / "alias.root"
    alias.symlink_to(path.name)
    with unchanged_input(path), viewer_session(folder, alias, quit_key=quit_key) as terminal:
        terminal.wait_for("5 bins", "Underflow", timeout=60)
        terminal.keys("r", "2", "Enter", "x", "y", "i")
        terminal.wait_for("2 bins", "Overflow 9", "x  first", "y  Bin content", "[i] Hide stats")
        terminal.keys("u", "0", "a", "4:3", "Enter")
        terminal.wait_for("5 bins", "Overflow 0", absent=("Aspect W:H", "log10"))
        terminal.keys("Down")
        terminal.wait_for("6x4 bins")
        terminal.keys("p", "x", "2", "Enter", "Home", "Up")
        terminal.wait_for("Projection X", "Y bins 2-3")
        terminal.keys("P")
        terminal.wait_for("Profile X", "Y bins 2-3", "TProfile")
        terminal.keys("Escape")
        terminal.wait_for("p project", absent=("Profile X",))
        terminal.keys("z", "I")
        terminal.wait_for("Header version")
        terminal.keys("Escape")
        terminal.wait_for("Arrows browse", absent=("Header version",))
        terminal.keys("s")
        terminal.wait_for("Terminal PNG directory")
        terminal.tmux("send-keys", "-l", str(alias))
        terminal.keys("Enter")
        terminal.wait_for("File exists")
        for keys, output in [(("S", "Enter"), "response-browser.png"), (("s", "Enter"), "response-terminal.png"),
                             (("s", "Tab", "Enter"), "response.png")]:
            terminal.keys(*keys)
            terminal.wait_for("Saved ", output, timeout=90)
            assert (folder / output).stat().st_size > 0
        terminal.keys("Down")
        terminal.wait_for(". energy", ". channel")
        terminal.keys("Down")
        terminal.wait_for("Values 50")
        if quit_key == "C-c":
            terminal.keys("a")
            terminal.wait_for("Aspect W:H")


def main():
    with tempfile.TemporaryDirectory() as temp:
        root = Path(temp)
        path = root / "signals.root"
        make_fixture(path)
        check_reader_startup(root, path)
        for stop in (signal.SIGTERM, signal.SIGHUP):
            folder = root / stop.name
            folder.mkdir()
            with viewer_session(folder, path, quit_key=stop) as terminal:
                terminal.wait_for("5 bins", "Underflow", timeout=60)
                viewer = int((folder / "truecolor.pid").read_text())
                children = Path(f"/proc/{viewer}/task/{viewer}/children").read_text().split()
                assert children
            assert all(not Path(f"/proc/{pid}").exists() for pid in children), children
        for mode, quit_key in [(0o644, "q"), (0o444, "C-c")]:
            folder = root / f"mode-{mode:o}"
            folder.mkdir()
            exercise(folder, mode, quit_key)
        binary = PROJECT / "target/release/root-browser"
        result = subprocess.run([binary, path], stdin=subprocess.DEVNULL, capture_output=True,
                                env={**os.environ, "ROOT_BROWSER_PYTHON": "/missing-interpreter"}, timeout=5)
        assert result.returncode == 1 and b"interactive terminal" in result.stderr, result
        master, slave = pty.openpty()
        try:
            for _ in range(30):
                result = subprocess.run([binary, path], stdin=slave, stdout=slave, stderr=subprocess.PIPE,
                                        env={**os.environ, "ROOT_BROWSER_PYTHON": "/bin/false"}, timeout=3)
                assert result.returncode == 1 and b"reader stopped" in result.stderr, result
            for name, contents in [("empty.root", b""), ("truncated.root", b"root"), ("text.root", b"plain text")]:
                path = root / name
                path.write_bytes(contents)
                with unchanged_input(path):
                    result = subprocess.run([binary, path], stdin=slave, stdout=slave, stderr=subprocess.PIPE,
                                            env={**os.environ, "ROOT_BROWSER_PYTHON": sys.executable}, timeout=60)
                    assert result.returncode == 1 and b"Not a readable ROOT file: " + os.fsencode(path) in result.stderr, result
        finally:
            os.close(slave)
            os.close(master)
        alias = root / "missing-link.root"
        alias.symlink_to("missing.root")
        result = subprocess.run([PROJECT / "target/release/root-browser", alias], capture_output=True,
                                env={**os.environ, "ROOT_BROWSER_PYTHON": "/missing-interpreter"}, timeout=5)
        assert result.returncode == 1 and os.fsencode(alias) in result.stderr and b"missing-interpreter" not in result.stderr, result
    print("Input integrity checks passed.")


if __name__ == "__main__":
    main()
