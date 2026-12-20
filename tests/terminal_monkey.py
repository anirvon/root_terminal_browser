"""Send random key, mouse, and resize events to a private viewer session."""

import argparse
from pathlib import Path
import json
import random
import tempfile

from terminal_views import MODES, PROJECT, make_fixture, viewer_session


KEYS = ("Up", "Down", "Left", "Right", "Home", "End", "PageUp", "PageDown", "Enter", "Escape", "Tab", "BSpace",
        "x", "y", "z", "0", "a", "i", "I", "r", "u", "U", "s", "S", "p", "P", "F1", "F9", "Space")
# Exclude the quit key and path components that could leave the test directory.
TEXT = "abcdefghijklmnoprstuvwxyz0123456789:-Δ測"


def actions(rng, count):
    width, height = 104, 28
    for _ in range(count):
        kind = rng.randrange(12)
        if kind == 0:
            width, height = rng.randint(24, 180), rng.randint(8, 58)
            yield ["resize", width, height]
        elif kind < 3:
            yield ["click", rng.randrange(3), rng.randint(1, width), rng.randint(1, height)]
        elif kind < 5:
            yield ["text", "".join(rng.choices(TEXT, k=rng.randint(1, 12)))]
        else:
            yield ["key", rng.choice(KEYS)]


def send(terminal, event):
    kind, *args = event
    if kind == "key" and len(args) == 1 and args[0] in KEYS:
        terminal.keys(args[0])
    elif kind == "text" and len(args) == 1 and 1 <= len(args[0]) <= 12 and all(ch in TEXT for ch in args[0]):
        terminal.tmux("send-keys", "-l", "--", args[0])
    elif kind == "resize" and len(args) == 2 and 24 <= args[0] <= 180 and 8 <= args[1] <= 58:
        terminal.tmux("resize-window", "-x", str(args[0]), "-y", str(args[1]))
    elif kind == "click" and len(args) == 3 and args[0] in range(3) and 1 <= args[1] <= 180 and 1 <= args[2] <= 58:
        button, x, y = args
        # SGR mouse reports contain a press and a release at the same cell.
        report = f"\x1b[<{button};{x};{y}M\x1b[<{button};{x};{y}m".encode("ascii")
        terminal.tmux("send-keys", "-H", *(f"{byte:02x}" for byte in report))
    else:
        raise ValueError(f"Invalid monkey event: {event!r}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--seed", type=int, default=1729)
    parser.add_argument("--steps", type=int, default=1000)
    parser.add_argument("--replay", type=Path, help="Read the mode and events from a saved trace.")
    args = parser.parse_args()
    if args.steps < 1:
        parser.error("--steps must be positive")
    rng = random.Random(args.seed)
    plan = json.loads(args.replay.read_text()) if args.replay else {"mode": rng.choice(list(MODES)), "events": list(actions(rng, args.steps))}
    trace = {"mode": plan["mode"], "events": []}
    with tempfile.TemporaryDirectory() as temp:
        folder = Path(temp)
        path = folder / "monkey.root"
        make_fixture(path)
        frame = ""
        try:
            with viewer_session(folder, path, plan["mode"], quit_key="C-c") as terminal:
                frame = terminal.wait_for("5 bins", "Underflow", timeout=60)
                for index, event in enumerate(plan["events"]):
                    trace["events"].append(event)
                    send(terminal, event)
                    if index % 32 == 0:
                        frame = terminal.tmux("capture-pane", "-p")
                # Prove the event loop can still process input after the random sequence.
                terminal.tmux("resize-window", "-x", "104", "-y", "28")
                # A bare Esc can consume the leading escape byte of Home in the same terminal read.
                # CSI 27 u encodes a complete Escape key even when both keys arrive together.
                # Leave the screenshot prompt, file information, and live projection if all three are open.
                terminal.tmux("send-keys", "-l", "\x1b[27u" * 3)
                terminal.keys("Home")
                terminal.wait_for("> # first;1 [TH1D]", "Underflow", timeout=90)
                terminal.keys("I")
                terminal.wait_for("Header version", "Esc back", timeout=15)
                terminal.keys("Escape")
                frame = terminal.wait_for("Underflow", absent=("Header version",))
        except Exception:
            artifacts = PROJECT / "test-artifacts"
            artifacts.mkdir(exist_ok=True)
            report = Path(tempfile.mkdtemp(prefix=f"monkey-{args.seed}-", dir=artifacts))
            (report / "trace.json").write_text(json.dumps(trace, ensure_ascii=False, indent=2), encoding="utf-8")
            (report / "last-frame.txt").write_text(frame, encoding="utf-8")
            print(f"Saved the input trace and last sampled frame in {report}", flush=True)
            raise
    print(f"Monkey session passed ({len(trace['events'])} events, {plan['mode']}).")


if __name__ == "__main__":
    main()
