"""Exercise the release executable in an isolated tmux session on Linux."""

from contextlib import contextmanager
from pathlib import Path
import os
import re
import shutil
import signal
import site
import subprocess
import sys
import tempfile
import termios
import time

from input_integrity import unchanged_input


if not __debug__:
    raise RuntimeError("Run the release tests with Python assertions enabled.")

PROJECT = Path(__file__).resolve().parents[1]
MODES = {"truecolor": ["TERM=xterm-256color", "COLORTERM=truecolor"], "indexed": ["TERM=xterm-256color"],
         "basic": ["TERM=xterm"], "monochrome": ["TERM=xterm-256color", "NO_COLOR=1"]}


def make_fixture(path):
    import numpy as np
    import uproot

    with uproot.recreate(path) as root:
        root["first"] = (np.array([1., 3., 5., 7., 9.]), np.arange(1., 7.))
        root["response"] = (np.arange(24.).reshape(6, 4), np.arange(1., 8.), np.array([0., 1., 2., 4., 8.]))
        tree = root.mktree("events", {"energy": "float64", "channel": "int32"})
        tree.extend({"energy": np.arange(50.), "channel": np.arange(50, dtype=np.int32)})
        root["negative"] = (-np.arange(24.).reshape(6, 4), np.arange(7.), np.arange(5.))
        root["spectra/energy"] = (np.array([3., 4.]), np.arange(3.))
        root["partial"] = (np.array([[7.5]]), np.array([2.2, 2.8]), np.array([3.1, 3.6]))


class Terminal:
    def __init__(self, socket):
        self.command = ["tmux", "-S", str(socket), "-f", "/dev/null"]

    def tmux(self, *args, check=True):
        return subprocess.run([*self.command, *args], check=check, text=True, capture_output=True, timeout=15).stdout

    def wait_for(self, *labels, absent=(), timeout=15):
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            frame = self.tmux("capture-pane", "-p")
            if all(text in frame for text in labels) and all(text not in frame for text in absent):
                return frame
            time.sleep(0.04)
        raise AssertionError((labels, absent, frame))

    def keys(self, *args):
        self.tmux("send-keys", *args)

    def set_scales(self, *keys):
        # Pass through file info to wait until the viewer has handled every toggle.
        self.keys(*keys, "I")
        self.wait_for("Header version")
        self.keys("I")
        return self.wait_for("Arrows browse", absent=("Header version", " log10 "))


def run_in_pane(binary, path, result):
    initial = termios.tcgetattr(sys.stdin)
    command = [binary, path]
    if os.environ.get("ROOT_BROWSER_TEST_VALGRIND") == "1":
        command = ["valgrind", "--leak-check=full", "--errors-for-leak-kinds=definite,indirect", "--error-exitcode=97",
                   f"--log-file={result}.valgrind", *command]
    with subprocess.Popen(command) as viewer:
        # tmux closes the pane on a failed test. Reap this runner's own viewer even if it has stopped responding.
        def hangup(signum, frame):
            raise SystemExit(1)

        signal.signal(signal.SIGHUP, hangup)
        try:
            Path(result).with_suffix(".pid").write_text(str(viewer.pid))
            status = viewer.wait()
        finally:
            if viewer.poll() is None:
                viewer.terminate()
                try:
                    viewer.wait(timeout=2)
                except subprocess.TimeoutExpired:
                    viewer.kill()
                    viewer.wait()
    report = Path(result).with_suffix(".tmp")
    report.write_text(f"exit={status} tty_restored={termios.tcgetattr(sys.stdin) == initial}")
    report.replace(result)


def plot_pane(frame, columns):
    left = max(18, min(columns // 3, 50)) + 1
    return "\n".join(line[left:].rstrip() for line in frame.splitlines()[2:-2]).rstrip()


def chart_bounds(frame, columns):
    lines = plot_pane(frame, columns).splitlines()
    row = next(i for i, line in enumerate(lines) if line.lstrip().startswith("x "))
    ticks = re.search(r" (\+[+:.-]+)$", lines[row - 2])
    title = re.fullmatch(r" *(x .*)", lines[row])
    assert ticks and title, lines[row - 2:row + 1]
    assert abs(ticks.start(1) + ticks.end(1) - title.start(1) - title.end(1)) <= 1, (ticks.string, title.string)
    top = row - 2
    spine = ticks.start(1)
    while top > 0 and lines[top - 1][spine:spine + 1] in {"|", "+", ":", "."}:
        top -= 1
    return spine + 1, ticks.end(1), top, row - 2


def check_x_title(frame, columns):
    left, right, top, bottom = chart_bounds(frame, columns)
    return right - left, bottom - top


def check_aspect(terminal, folder):
    from PIL import Image

    default = terminal.wait_for("5 bins", "Underflow")
    terminal.keys("a")
    terminal.wait_for("Aspect W:H or auto")
    terminal.keys("1:1", "Enter")
    square = terminal.wait_for("5 bins", absent=("Aspect W:H",))
    width, height = check_x_title(square, 104)
    assert width == 2 * height  # tmux supplies no pixel size. The viewer uses 1:2 cells.
    terminal.keys("Down")
    frame = terminal.wait_for("6x4 bins", "COLZ  response")
    width, height = check_x_title(frame, 104)
    assert width == 2 * height
    # A browser screenshot keeps the entire terminal even when the plot uses a square aspect ratio.
    dest = folder / "Screenshots"
    terminal.keys("S")
    terminal.wait_for("Screenshot directory:", "Enter save", "Esc cancel", absent=("Tab ROOT plot",))
    terminal.tmux("send-keys", "-l", str(dest))
    terminal.keys("Enter")
    terminal.wait_for("Saved ", "response-browser.png")
    with Image.open(dest / "response-browser.png") as image:
        assert image.info["Description"] == frame.rstrip()
        assert image.width % 104 == 0 and image.height % 28 == 0 and image.width > image.height, image.size
    terminal.keys("s", "Enter")
    terminal.wait_for("Saved ", "response-terminal.png")
    terminal.keys("s", "Tab", "Enter")
    terminal.wait_for("Saved ", str(dest / "response.png"), timeout=90)
    for name in ["response-terminal.png", "response.png"]:
        with Image.open(dest / name) as image:
            assert image.width == image.height, image.size
            if "terminal" in name:
                assert image.info["Description"].rstrip() == plot_pane(frame, 104)
    terminal.keys("a", "0:1", "Enter")
    terminal.wait_for("Use a positive aspect ratio")
    terminal.keys("a")
    terminal.wait_for("[1.000]")
    terminal.keys("Escape")
    terminal.wait_for("6x4 bins", absent=("Aspect W:H",))
    terminal.keys("a", "16:9", "Enter")
    terminal.tmux("resize-window", "-x", "94", "-y", "30")
    frame = terminal.wait_for("-" * 31 + "+" + "-" * 62, "COLZ  response", "6x4 bins", absent=("Aspect W:H",))
    width, height = check_x_title(frame, 94)
    assert abs(width * 0.5 - height * 16 / 9) <= 1
    for keys, name in [(("s", "Enter"), "response-terminal-2.png"), (("s", "Tab", "Enter"), "response-2.png")]:
        terminal.keys(*keys)
        terminal.wait_for("Saved ", str(dest / name), timeout=90)
        with Image.open(dest / name) as image:
            assert image.width * 9 == image.height * 16
    terminal.keys("a", "auto", "Enter", "Home")
    terminal.tmux("resize-window", "-x", "104", "-y", "28")
    frame = terminal.wait_for("-" * 34 + "+" + "-" * 69, "5 bins", "Underflow")
    assert check_x_title(frame, 104) == check_x_title(default, 104)


def check_contour_boundaries(folder):
    import numpy as np
    import uproot
    from PIL import Image

    path = folder / "contours.root"
    fractions = np.array([0., .1, .1249, .125, .126, .2499, .25, .5, .875, 1.])
    palette = [(0, 34, 78), (33, 59, 110), (76, 85, 108), (108, 110, 114), (142, 137, 120), (177, 165, 112), (217, 197, 92), (254, 232, 56)]
    with uproot.recreate(path) as root:
        for name, values in [("linear", 1 + 100 * fractions), ("logarithmic", 10 ** (2 * fractions))]:
            root[name] = values[:, None], np.arange(len(values) + 1.), np.array([1., 2.])
    with viewer_session(folder, path) as terminal:
        for name in ("linear", "logarithmic"):
            if name == "logarithmic":
                terminal.keys("Down")
                terminal.wait_for("COLZ  logarithmic")
                terminal.set_scales("z")
            frame = plot_pane(terminal.wait_for("10x1 bins", "COLZ  " + name), 104).splitlines()
            title = next(i for i, line in enumerate(frame) if line.strip() == "x  X")
            baseline = re.search(r" (\+[+:.-]+)$", frame[title - 2])
            left, right = baseline.start(1) + 1, baseline.end(1)
            terminal.keys("s", "Tab", "Enter")
            terminal.wait_for("Saved ", name + ".png")
            with Image.open(folder / (name + ".png")) as image:
                pixels = image.convert("RGB")
                for i in range(len(fractions)):
                    center = (i + 0.5) / len(fractions)
                    glyph = frame[title - 3][left + int(center * (right - left))]
                    color = pixels.getpixel((int((0.10 + center * 0.74) * pixels.width), pixels.height // 2))
                    assert palette.index(color) == ".:-=+*#@".index(glyph), (name, fractions[i], glyph, color)


def check_palette(terminal, mode, folder):
    import numpy as np
    from PIL import Image

    terminal.keys("Down")
    frame = terminal.wait_for("COLZ  response", "6x4 bins", "z  Bin content")
    border_row = next(i for i, line in enumerate(frame.splitlines()) if re.search(r"\+-{6,}\+", line[35:]))
    assert re.search(r"\|\s*Entries\s+276\s*\|", frame.splitlines()[border_row + 1])
    assert all(glyph * 2 in frame for glyph in ".:-=+*#@"), frame
    colored = terminal.tmux("capture-pane", "-p", "-e")
    if mode == "truecolor":
        assert "48;2;" in colored and "38;2;82;135;153" in colored
    elif mode == "indexed":
        assert "48;5;" in colored and "48;2;" not in colored
    elif mode == "basic":
        assert re.search(r"(?:\x1b\[|;)44[;m]", colored) and "48;" not in colored
    else:
        assert not re.search(r"(?:\x1b\[|;)(?:3[0-8]|4[0-8]|9[0-7]|10[0-7])[;m]", colored), repr(colored)
    frame = terminal.set_scales("x", "y", "z")
    assert all(label in frame for label in ("x  X", "y  Y", "z  Bin content", "Std Dev x", "Std Dev y"))
    plot = plot_pane(frame, 104).splitlines()
    title_row = next(i for i, line in enumerate(plot) if line.strip() == "x  X")
    labels = plot[title_row - 1]
    assert labels.split() == list("1234567")
    first, last = labels.index("1"), labels.index("7")
    for value in range(1, 8):
        cell = first + round(np.log(value) / np.log(7) * (last - first))
        assert labels[cell] == str(value) and plot[title_row - 2][cell] == "+"
    check_x_title(frame, 104)
    terminal.keys("s")
    terminal.wait_for("Terminal PNG directory", "Tab ROOT plot")
    directory = folder / mode
    terminal.tmux("send-keys", "-l", str(directory))
    terminal.tmux("resize-window", "-x", "50", "-y", "15")
    terminal.wait_for("Tab ROOT plot", absent=("[TH2D]",))
    terminal.keys("Enter")
    terminal.wait_for("Saved ", absent=("Tab ROOT plot",))
    # A long destination may be clipped in the small terminal. Restore its width to check the status.
    terminal.tmux("resize-window", "-x", "104", "-y", "28")
    terminal.wait_for("Saved ", "response-terminal.png")
    with Image.open(directory / "response-terminal.png") as image:
        assert image.info["Description"].rstrip() == plot_pane(frame, 104)
        assert image.width % 69 == 0 and image.height % 24 == 0
        assert "Objects" not in image.info["Description"] and "Arrows browse" not in image.info["Description"]
        pixels = np.array(image.convert("RGB"))
        if mode == "monochrome":
            assert np.array_equal(pixels[:, :, 0], pixels[:, :, 1]) and np.array_equal(pixels[:, :, 1], pixels[:, :, 2])
        elif mode == "truecolor":
            for color in ([0, 34, 78], [254, 232, 56]):
                assert (pixels == color).all(axis=2).sum() > 100
    terminal.tmux("resize-window", "-x", "50", "-y", "15")
    terminal.wait_for("x  X", "y  Y", "z  Bin content", "6x4 bins", absent=("[TH2D]",))
    terminal.set_scales("0")


@contextmanager
def viewer_session(folder, path, mode="truecolor", quit_key="q"):
    terminal = Terminal(folder / (mode + ".sock"))
    result = folder / (mode + ".exit")
    result.unlink(missing_ok=True)
    settings = MODES[mode]
    # Resolve the environment directory. The executable itself can be a symlink to the system Python.
    executable = Path(sys.executable)
    python = executable.parent.resolve() / executable.name
    pythonpath = os.environ.get("PYTHONPATH", "")
    if site.ENABLE_USER_SITE:
        pythonpath = os.pathsep.join([site.getusersitepackages(), pythonpath])
    if mode == "monochrome" and (PROJECT / ".venv/bin/python").is_file():
        # The checkout must find its own interpreter from a data directory, even without python3 on PATH.
        settings = [*settings, "ROOT_BROWSER_PYTHON=", "VIRTUAL_ENV=", "PATH="]
    with unchanged_input(path):
        try:
            terminal.tmux("new-session", "-d", "-c", str(folder), "-x", "104", "-y", "28", "env", "-u", "NO_COLOR", "-u", "COLORTERM",
                          f"HOME={folder}", f"PYTHONPATH={pythonpath}", f"ROOT_BROWSER_PYTHON={python}", *settings, str(python),
                          str(Path(__file__).resolve()), "--in-pane", str(PROJECT / "target/release/root-browser"), str(path), str(result))
            terminal.tmux("set", "-g", "status", "off")
            yield terminal
            if isinstance(quit_key, signal.Signals):
                os.kill(int(result.with_suffix(".pid").read_text()), quit_key)
            else:
                terminal.keys(quit_key)
            deadline = time.monotonic() + 8
            while not result.is_file() and time.monotonic() < deadline:
                time.sleep(0.04)
            assert result.is_file(), f"The viewer did not exit on {quit_key} in {mode} mode."
            assert result.read_text() == "exit=0 tty_restored=True", (mode, result.read_text())
        except Exception:
            if result.is_file():
                print(result.read_text(), file=sys.stderr)
            log = Path(str(result) + ".valgrind")
            if log.is_file():
                print(log.read_text(), file=sys.stderr)
            print(terminal.tmux("capture-pane", "-p", check=False), file=sys.stderr)
            raise
        finally:
            terminal.tmux("kill-server", check=False)


def check(folder, path, mode):
    import pyte

    with viewer_session(folder, path, mode) as terminal:
        first = terminal.wait_for("5 bins", "Underflow", "ROOT 6.", timeout=60)
        check_x_title(first, 104)
        banner = subprocess.check_output([PROJECT / "target/release/root-browser", "--version"], text=True).strip()
        assert re.fullmatch(r"ROOT browser v\d+\.\d+\.\d+(?:[-+][\w.+-]+)?", banner)
        header = first.splitlines()[0]
        assert header.lstrip().startswith(banner) and header.rstrip().endswith("[i] Show stats") and "Std Dev" not in first
        styled_header = terminal.tmux("capture-pane", "-p", "-e").splitlines()[0]
        header_cells = pyte.Screen(104, 1)
        pyte.Stream(header_cells).feed(styled_header)
        shortcut = header_cells.buffer[0][header.index("[i]")]
        assert shortcut.bold and (mode == "monochrome" or shortcut.fg != "default"), repr(styled_header)
        assert str(path) in "".join(line[:34].strip() for line in first.splitlines())
        if mode == "truecolor":
            from PIL import Image
            terminal.keys("s", "Enter")
            terminal.wait_for("Saved ", "first-terminal.png")
            with Image.open(folder / "first-terminal.png") as image:
                assert image.info["Description"].rstrip() == plot_pane(first, 104)
        terminal.keys("i")
        terminal.wait_for("[i] Hide stats", "Mean", "Std Dev")
        if mode == "truecolor":
            check_controls(terminal, folder, path)
            check_aspect(terminal, folder)
        check_palette(terminal, mode, folder)


def check_controls(terminal, folder, path):
    import numpy as np
    from PIL import Image

    keys, wait_for, tmux = terminal.keys, terminal.wait_for, terminal.tmux
    destination = folder / "quiet plots"
    original = wait_for("5 bins", "Underflow")
    keys("C-q", "M-q", "C-s", "C-z", "M-x", "r", "q", "3")
    wait_for("Rebin group size: 3_")
    keys("Escape")
    assert wait_for("Arrows browse", absent=("Rebin group size",)) == original
    keys("r", "0", "Enter")
    wait_for("Use a group size", "5 bins")
    keys("r", "3")
    wait_for("Rebin group size: 3")
    keys("Escape")
    wait_for("5 bins", "Arrows browse", absent=("Rebin group size",))
    keys("r", "2", "Enter", "y", "s", "Tab", "Enter")
    wait_for("Saved ", "first.png", "2 bins", "Overflow 9", timeout=90)
    keys("r", "2", "Enter")
    wait_for("1 bin   Entries", "Overflow 9")
    keys("u")
    wait_for("2 bins", "Overflow 9")
    keys("x", "U")
    wait_for("5 bins", "Overflow 0", "x  first", "y  Bin content")
    terminal.set_scales("0")
    keys("Down")
    wait_for("COLZ  response", "6x4 bins", "z  Bin content")
    terminal.set_scales("x", "y", "z")
    keys("s", "Tab")
    tmux("send-keys", "-l", str(destination))
    keys("Enter")
    wait_for("Saved ", "response.png", timeout=90)
    keys("i")
    wait_for("6x4 bins", absent=("Std Dev x",))
    keys("s", "Tab", "Enter")
    wait_for("response-2.png", timeout=90)
    for saved in [folder / "first.png", destination / "response.png", destination / "response-2.png"]:
        with Image.open(saved) as image:
            assert image.format == "PNG" and image.width > 1000
            assert image.info["Description"] == ("2 bins   Entries 25   Underflow 0   Overflow 9" if saved.stem == "first"
                                                 else "6 × 4 bins   Entries 276")
            pixels = np.array(image.convert("RGB"))
            assert (pixels < 150).any(axis=2).sum() > 5000
    with Image.open(destination / "response.png") as shown, Image.open(destination / "response-2.png") as hidden:
        changes = np.any(np.asarray(shown) != np.asarray(hidden), axis=2)
        # The zero bin in the lower left occupies the most empty space on these logarithmic axes.
        assert changes[shown.height // 2:, :shown.width // 2].any()
        assert not changes[:shown.height // 2].any() and not changes[:, shown.width // 2:].any()
    keys("s")
    tmux("send-keys", "-l", str(path))
    keys("Enter")
    wait_for("File exists", "COLZ  response")
    keys("s")
    wait_for("PNG directory")
    keys("Escape")
    wait_for("Arrows browse")
    keys("Down")
    wait_for("> - events;1", "50 entries, 2 branches", ". energy", ". channel")
    keys("Down", "Down", "Up", "Down")
    wait_for("events;1/channel", "Values 50")
    wait_for("Values 50", absent=("Std Dev",))
    keys("s", "Tab", "Enter")
    wait_for("Saved ", "channel.png", timeout=90)
    with Image.open(destination / "channel.png") as image:
        assert image.info["Title"] == "channel" and "Finite 50   Non-finite 0" in image.info["Description"]
    branch_frame = terminal.set_scales("y")
    assert "Values 50" in branch_frame
    check_x_title(branch_frame, 104)
    keys("s", "Enter")
    wait_for("Saved ", "channel-terminal.png")
    with Image.open(destination / "channel-terminal.png") as image:
        assert image.info["Description"].rstrip() == plot_pane(branch_frame, 104)
        assert "Std Dev" not in image.info["Description"]
    keys("i")
    wait_for("Std Dev", "Mean")
    keys("s", "Enter")
    wait_for("channel-terminal-2.png")
    with Image.open(destination / "channel-terminal-2.png") as image:
        assert "Std Dev" in image.info["Description"]
    keys("Left", "Left")
    wait_for("> + events;1", absent=(". channel",))
    keys("Down")
    wait_for("COLZ  negative", "6x4 bins")
    keys("z")
    wait_for("Log Z needs positive bins")
    keys("0")
    wait_for("COLZ  negative", "6x4 bins", absent=("Log Z needs",))
    keys("Down")
    wait_for("> + spectra;1 [TDirectory] (1)", "1 object", "Enter open", absent=("# energy;1",))
    keys("Down")
    wait_for("COLZ  partial", absent=("# energy;1",))
    keys("Up")
    wait_for("> + spectra;1", "Enter open", absent=("# energy;1",))
    keys("Enter")
    wait_for("> - spectra;1 [TDirectory] (1)", "1 object", "# energy;1", "Enter close")
    keys("Enter")
    wait_for("> + spectra;1", absent=("# energy;1",))
    keys("Up")
    wait_for("COLZ  negative")
    keys("Down")
    wait_for("> + spectra;1", "Enter open", absent=("# energy;1",))
    keys("Right")
    wait_for("> - spectra;1", "# energy;1")
    keys("Right")
    wait_for("spectra;1/energy;1", "2 bins   Entries 7")
    keys("Left", "Left")
    wait_for("> + spectra;1", absent=("# energy;1",))
    keys("End")
    wait_for("COLZ  partial")
    keys("x", "y", "z", "s", "Tab", "Enter")
    wait_for("partial.png", "x  X", timeout=90)
    with Image.open(destination / "partial.png") as image:
        assert image.info["Title"] == "partial"
    keys("Home")
    wait_for("5 bins", "Overflow 0")
    keys("Down")
    wait_for("6x4 bins")
    tmux("resize-window", "-x", "50", "-y", "15")
    check_x_title(wait_for("y  Y", "x  X", "z  Bin content", "6x4 bins", absent=("[TH2D]",)), 50)
    tmux("resize-window", "-x", "40", "-y", "10")
    wait_for("Shift+arrows pan", "> # response;1", "COLZ  response")
    tmux("resize-window", "-x", "104", "-y", "28")
    wait_for("COLZ  response", "6x4 bins", "Arrows browse")
    keys("I")
    info = wait_for("Header version", "selection and export.ROOT")
    keys("S", "Enter")
    wait_for("Header version", "Saved ", "file-info-browser.png")
    with Image.open(destination / "file-info-browser.png") as image:
        assert image.info["Description"] == info.rstrip()
    keys("Escape")
    wait_for("Arrows browse")
    keys("Home")
    wait_for("5 bins", "Overflow 0")


def make_graph_fixture(path):
    from array import array
    import ROOT

    x = array("d", [-1, 1, 30, 100])
    y = array("d", [1, 10, 40, -1])
    points = ROOT.TGraphAsymmErrors(4, x, y)
    points.SetPointError(2, 10, 40, 28, 10)
    points.SetNameTitle("scan", "Detector scan;Time [ns];Signal [mV]")
    member = ROOT.TGraph(4, x, y)
    member.SetNameTitle("sample", "Group member;Time [ns];Signal [mV]")
    group = ROOT.TMultiGraph("group", "")
    group.Add(member)
    ROOT.SetOwnership(member, False)
    with ROOT.TFile(str(path), "RECREATE"):
        points.Write()
        group.Write()
        ROOT.TH1D("counts", "Counts", 5, 0, 5).Write()
        ROOT.TGraph2D().Write("surface")
        ROOT.TGraphBentErrors().Write("bent")


def graph_cells(frame):
    left, right, top, bottom = chart_bounds(frame, 104)
    return "\n".join(line[left:right] for line in plot_pane(frame, 104).splitlines()[top:bottom])


def check_graphs(folder):
    from PIL import Image

    path = folder / "graphs.root"
    make_graph_fixture(path)
    with viewer_session(folder, path) as terminal:
        keys, wait_for = terminal.keys, terminal.wait_for
        original = wait_for("> * scan;1", "Detector scan", "x  Time [ns]", "y  Signal [mV]", "4 points", "x/y log", absent=("rebin",))
        cells = graph_cells(original)
        # Only the third point has errors. Its longer bars extend to the right and down.
        bars = re.search(r"(-+)\*(-+)", cells)
        assert cells.count("*") == 4 and bars and len(bars[2]) > len(bars[1]), original
        assert cells[bars.end():].count("|") > cells[:bars.start()].count("|") > 0, original
        assert terminal.set_scales("r", "u") == original
        # Two points have a nonpositive coordinate. Only the other two can appear on log axes.
        assert graph_cells(terminal.set_scales("x")).count("*") == 3
        logged = terminal.set_scales("y")
        assert graph_cells(logged).count("*") == 2, logged
        assert terminal.set_scales("0") == original
        keys("i")
        shown = wait_for("Points", "Std Dev x", "Std Dev y")
        assert re.search(r"Points\s+4\b", shown) and re.search(r"Mean x\s+32\.5\b", shown), shown
        keys("s", "Enter")
        wait_for("Saved ", "scan-terminal.png")
        with Image.open(folder / "scan-terminal.png") as image:
            assert image.info["Description"].rstrip() == plot_pane(shown, 104)
        keys("s", "Tab", "Enter")
        wait_for("Saved ", "scan.png", timeout=90)
        with Image.open(folder / "scan.png") as image:
            assert image.info["Title"] == "Detector scan" and "4 points" in image.info["Description"]
            # The horizontal error bar crosses the middle of the frame, away from the axes and statistics box.
            middle = image.crop((image.width * 2 // 5, image.height // 5, image.width * 3 // 5, image.height // 2))
            assert middle.convert("L").getextrema()[0] < 150
        keys("i", "Down")
        wait_for("> - group;1", "* sample")
        keys("Right")
        nested = wait_for("group;1/sample", "Group member", "4 points")
        plain = graph_cells(nested)
        assert plain.count("*") == 4 and "-" not in plain and "|" not in plain, nested
        keys("Down")
        wait_for("> # counts;1", "5 bins", "r rebin", "Underflow")
        for name, kind in (("surface", "TGraph2D"), ("bent", "TGraphBentErrors")):
            keys("Down")
            view = wait_for(f"> ? {name};1", "Display is not currently supported", "https://github.com/anirvon/root_terminal_browser")
            assert kind in plot_pane(view, 104)
        keys("Home")
        restored = wait_for("Detector scan", "4 points")
        assert plot_pane(restored, 104) == plot_pane(original, 104)


def check_projection_band(terminal):
    import pyte

    # There are more Y bins than rows and fewer X bins than columns. Only (10, 6) has data.
    columns, rows = 126, 32
    terminal.tmux("resize-window", "-x", str(columns), "-y", str(rows))
    terminal.keys("Down")
    terminal.wait_for("40x32 bins", "p project")
    for axis, band, step, filled in (("X", "Y", "Up", 6), ("Y", "X", "Right", 10)):
        for width in (1, 2, 3):
            thickness = set()
            terminal.keys("p", axis.lower(), str(width), "Enter", "Home")
            for first in range(1, filled + 2):
                if first > 1:
                    terminal.keys(step)
                label = f"bin {first}" if width == 1 else f"bins {first}-{first + width - 1}"
                frame = terminal.wait_for(f"Projection {axis}", f"{band} {label} ")
                screen = pyte.Screen(columns, rows)
                pyte.Stream(screen).feed(terminal.tmux("capture-pane", "-p", "-e").rstrip("\n").replace("\n", "\r\n"))
                # The foreground color identifies the highlight even on blank cells.
                strip = [(x, y, cell.data) for y, row in screen.buffer.items() for x, cell in row.items() if cell.fg == "081b26"]
                thickness.add(len({y if axis == "X" else x for x, y, _ in strip}))
                inside = first <= filled < first + width
                assert strip and any(glyph != " " for _, _, glyph in strip) == inside, frame
                assert any("#" in line[columns // 2:] for line in frame.splitlines()) == inside, frame
                # In 20 rows, Y bins 5 and 6 share a one-row strip. A selected peak must not remain in the row above it.
                if axis == "X" and inside:
                    xs = {x for x, _, _ in strip}
                    peaks = [(x, y) for y, row in screen.buffer.items() for x, cell in row.items() if x in xs and cell.data == "@"]
                    assert len(peaks) == 1, (label, peaks, frame)
            assert len(thickness) == 1, (axis, width, thickness)
            terminal.keys("Escape")
            terminal.wait_for("p project")

    # A full profile on a rectangular map keeps all bins when the user switches axes.
    terminal.keys("P", "x", "Enter")
    terminal.wait_for("Profile X", "Y bins 1-32", "40 bins   Entries 7", "Filled 1")
    terminal.keys("y")
    terminal.wait_for("Profile Y", "X bins 1-40", "32 bins   Entries 7", "Filled 1")
    terminal.keys("1", "Enter", "Home")
    terminal.wait_for("X bin 1 ", "No defined bin means.", "Filled 0")
    terminal.keys(*(["Right"] * 9))
    frame = terminal.wait_for("X bin 10 ", "Profile Y", "Filled 1", absent=("No defined bin means.",))
    assert sum(line[columns // 2:].count("*") for line in frame.splitlines()) == 1, frame
    terminal.keys("Escape")
    terminal.wait_for("P profile")


def check_profiles(folder, sample):
    from PIL import Image

    with viewer_session(folder, sample) as terminal:
        keys, wait_for = terminal.keys, terminal.wait_for
        wait_for("* profile;1 [TProfile]", "11 points")
        keys("End", "Up", "Up", "Up")
        frame = wait_for("> * profile;1", "Mean signal [mV]", "20 bins   Entries 2048", "TProfile   Filled 13", absent=("r rebin",))
        plot = plot_pane(frame, 104)
        assert plot.count("*") == 13, plot
        keys("i")
        stats = wait_for("Mean x", "Std Dev y", absent=("Points",))
        assert re.search(r"Entries\s+2048\s+\|", stats), stats
        keys("s", "Enter")
        wait_for("Saved ", "profile-terminal.png")
        with Image.open(folder / "profile-terminal.png") as image:
            assert image.info["Description"].rstrip() == plot_pane(stats, 104)
        keys("i")
        logged = plot_pane(terminal.set_scales("x", "y"), 104)
        assert logged != plot and logged.count("*") == 13, logged
        assert plot_pane(terminal.set_scales("0"), 104) == plot

        keys("Up", "Up", "Enter")
        wait_for("> - maps;1", "5 objects")
        keys("Down")
        original = wait_for("40x40 bins", "P profile")
        keys("P")
        wait_for("Profile axis", "mean Y vs X", "mean X vs Y")
        keys("x", "0", "Enter")
        wait_for("Use 1 to 40")
        keys("Enter")
        wait_for("Profile X", "Y bins 1-40", "Mean Measured energy [GeV]", "40 bins   Entries 2048", "Filled 24")
        # A pointer motion must not turn the full profile into a partial one.
        terminal.tmux("send-keys", "-l", "\x1b[<35;24;12M")
        keys("i")
        wait_for("Std Dev y", "Y bins 1-40")
        keys("5", "Enter")
        wait_for("Y bins 18-22", "Entries 960", "Filled 14")
        keys("Up")
        wait_for("Profile X", "Y bins 19-23")
        keys("p")
        wait_for("Projection X", "Y bins 19-23", "Underflow", absent=("TProfile",))
        keys("P")
        wait_for("Profile X", "Y bins 19-23", "Std Dev y")
        keys("y")
        live = wait_for("Profile Y", "X bins 18-22", "Mean Generated energy [GeV]", "Entries 1035", "Backspace/Esc back")
        keys("I")
        wait_for("Header version", "Backspace/Esc back")
        keys("BSpace")
        wait_for(live.rstrip())
        keys("s", "draft", "BSpace")
        wait_for("PNG directory: draf_", "Profile Y")
        keys("Escape")
        wait_for(live.rstrip())
        keys("s", "Enter")
        wait_for("Saved ", "energy-profileY-18-22-terminal.png")
        with Image.open(folder / "energy-profileY-18-22-terminal.png") as image:
            text = image.info["Description"]
            assert "X bins 18-22" in text and "COLZ  Energy response" in text and "Profile Y" in text
        keys("s", "Tab", "Enter")
        wait_for("Saved ", "energy-profileY-18-22.png", timeout=90)
        with Image.open(folder / "energy-profileY-18-22.png") as image:
            assert image.info["Title"] == "Profile Y | X bins 18-22 | Energy response"
            assert image.info["Description"] == "TProfile   Bins 40   Occupied 18   Entries 1035"
        keys("BSpace")
        assert wait_for("P profile", "40x40 bins", absent=("Profile Y",)) == original


def check_projections(folder):
    import numpy as np
    import uproot
    from PIL import Image

    path = folder / "projections.root"
    # Equal axis lengths but different slice totals expose swapped axes.
    counts = np.arange(1., 65.).reshape(8, 8)
    with uproot.recreate(path) as root:
        root["counts"] = (counts, np.arange(9.), np.arange(9.))
        sparse = np.zeros((40, 32))
        sparse[9, 5] = 7
        root["sparse"] = (sparse, np.arange(41.), np.arange(33.))
    with viewer_session(folder, path) as terminal:
        keys, wait_for, tmux = terminal.keys, terminal.wait_for, terminal.tmux
        original = wait_for("COLZ  counts", "8x8 bins", "p project")
        keys("p")
        wait_for("Projection axis")
        keys("Escape")
        assert wait_for("p project", absent=("Projection axis",)) == original
        for width in ("0", "9"):
            keys("p", "x")
            wait_for("Y bins")
            keys(width, "Enter")
            wait_for("Use 1 to 8")
            keys("Escape")
            assert wait_for("p project", absent=("Use 1 to 8",)) == original

        for axis, band, step, back, entries in (("X", "Y", "Up", "Down", counts[:, :2].sum()), ("Y", "X", "Right", "Left", counts[:2, :].sum())):
            title = f"Projection {axis}"
            keys("p", axis.lower(), "2", "Enter", "Home")
            wait_for(title, f"{band} bins 1-2")
            keys("i")
            stats = wait_for("Mean", "Std Dev")
            assert re.search(rf"Entries\s+{int(entries)}\b", stats), stats
            keys("i", step)
            wait_for(title, f"{band} bins 2-3", absent=("Std Dev",))
            keys("End")
            wait_for(title, f"{band} bin 8")
            keys(back)
            wait_for(title, f"{band} bins 7-8")

            # SGR 35 reports mouse motion with no button held. Move from the final band to the middle of the map.
            tmux("send-keys", "-l", "\x1b[<35;24;12M")
            moved = wait_for(title, f"{band} bins ", absent=(f"{band} bins 7-8",))
            selection = re.search(rf"{band} bins ([3-6])-([4-7])", moved)
            assert selection and int(selection[2]) == int(selection[1]) + 1, moved
            tmux("resize-window", "-x", "80", "-y", "24")
            wait_for(title, selection[0])
            keys(step)
            wait_for(title, f"{band} bins {int(selection[1]) + 1}-{int(selection[2]) + 1}")
            tmux("resize-window", "-x", "104", "-y", "28")
            keys("Escape")
            # A resized tmux pane can still show the previous frame until the viewer handles SIGWINCH.
            wait_for(original.rstrip())

        keys("p", "x", "Enter", "Home")
        wait_for("Projection X", "Y bin 1")
        keys("+", "Space", "y")
        wait_for("Projection Y", "X bins 4-5", "follow mouse")
        # Pausing mouse motion still permits deliberate clicks.
        tmux("send-keys", "-l", "\x1b[<35;9;12M")
        keys("Right")
        wait_for("X bins 5-6")
        tmux("send-keys", "-l", "\x1b[<0;9;12M\x1b[<0;9;12m")
        wait_for("X bins 1-2")
        keys("3", "Enter")
        wait_for("Projection Y", "X bins 1-3", "Backspace/Esc back")
        keys("2", "5", "BSpace")
        wait_for("Projection Y", ": 2_", "Enter apply", "Esc cancel")
        keys("Escape")
        frame = wait_for("Projection Y", "X bins 1-3", "Backspace/Esc back", absent=("Esc cancel",))
        keys("S")
        wait_for("Screenshot directory:")
        # A resize must keep the original frame and bring the result into view in the small window.
        tmux("resize-window", "-x", "40", "-y", "10")
        wait_for("Screenshot directory:", "Enter save", absent=("Projection Y",))
        keys("Enter")
        wait_for("Saved ")
        tmux("resize-window", "-x", "104", "-y", "28")
        wait_for("Saved ", "counts-projY-1-3-browser.png")
        with Image.open(folder / "counts-projY-1-3-browser.png") as image:
            assert image.info["Description"] == frame.rstrip()
        keys("-", "s", "Enter")
        wait_for("Saved ", "counts-projY-1-2-terminal.png")
        with Image.open(folder / "counts-projY-1-2-terminal.png") as image:
            description = image.info["Description"]
            assert "X bins 1-2" in description and "Projection Y" in description and "COLZ  counts" in description
        keys("s", "Tab", "Enter")
        wait_for("Saved ", "counts-projY-1-2.png", timeout=90)
        with Image.open(folder / "counts-projY-1-2.png") as image:
            assert "Projection Y" in image.info["Title"] and "Entries 136" in image.info["Description"]
        keys("BSpace")
        assert wait_for("p project", "8x8 bins", absent=("Projection Y",)) == original
        # All movement must stay on the saved map, including when logarithmic axes are active.
        logged = terminal.set_scales("x", "y", "z")
        keys("p", "y", "Enter", "End")
        wait_for("Projection Y", "X bin 8")
        tmux("send-keys", "-l", "\x1b[<35;24;12M")
        wait_for("X bin 1", "Projection Y")
        keys("Escape")
        assert wait_for("p project", absent=("Projection Y",)) == logged
        check_projection_band(terminal)


def check_unsupported(folder):
    import uproot

    path = folder / "unsupported.root"
    with uproot.recreate(path) as root:
        root["note"] = "Run data"
        tree = root.mktree("events", {"name": "string"})
        tree.extend({"name": ["example"]})
    repo = "https://github.com/anirvon/root_terminal_browser"
    for mode in ("truecolor", "monochrome"):
        with viewer_session(folder, path, mode) as terminal:
            screen = terminal.wait_for("> ? note;1", "Display is not currently supported", "Request support on GitHub", repo, absent=("s PNG",))
            assert "TObjString" in plot_pane(screen, 104)
            terminal.keys("s", "Down")
            terminal.wait_for("events;1", "1 branch", absent=(repo, "PNG directory"))
            terminal.keys("Down")
            terminal.wait_for("events;1/name", "Display is not currently supported", repo)
            terminal.tmux("resize-window", "-x", "50", "-y", "15")
            terminal.wait_for("Display is not currently", "supported for this object.", "https://github.com/anirvon/", "root_terminal_browser")


def check_demo_ticks(axis, marks):
    # Keep ROOT's default ticks. A bin can span several tick intervals, for example on a channel axis.
    assert axis.member("fNdivisions") == 510
    bins = axis.member("fNbins")
    ticks = [cell for cell, mark in enumerate(marks) if mark in "+:"]
    for edge in range(bins + 1):
        position = edge * (len(marks) - 1) / bins
        assert any(abs(cell - position) <= 0.5 for cell in ticks), (edge, position, marks)


def check_demo_histograms(folder, sample):
    import numpy as np
    import uproot

    # Use enough cells to resolve each bin. Compute the bin at each cell center with integer arithmetic.
    width, height = 180, 63
    with viewer_session(folder, sample) as terminal, uproot.open(sample) as source:
        terminal.tmux("resize-window", "-x", str(width), "-y", str(height))
        terminal.wait_for("11 points", "-" * 50 + "+" + "-" * (width - 51))
        terminal.keys("Down", "Down")
        for section in ("spectra", "maps"):
            terminal.keys("Enter")
            terminal.wait_for(f"> - {section};1", "5 objects", "# energy")
            for name, hist in source[section].items():
                terminal.keys("Down")
                frame = terminal.wait_for(f"{section};1/{name}", "bins", "Entries ")
                lines = plot_pane(frame, width).splitlines()
                left, right, top, bottom = chart_bounds(frame, width)
                cols, rows = right - left, bottom - top
                actual = np.array([list(line.ljust(right)[left:right]) for line in lines[top:bottom]])
                values = hist.values().astype(float)
                assert cols >= values.shape[0]
                check_demo_ticks(hist.axis(0), lines[bottom][left - 1:right])
                x = (2 * np.arange(cols) + 1) * values.shape[0] // (2 * cols)
                if values.ndim == 1:
                    heights = np.floor(values[x] / values.max() * rows + 0.5)
                    heights = np.maximum(heights, values[x] > 0)
                    expected = np.where(np.arange(rows, 0, -1)[:, None] <= heights, "#", " ")
                else:
                    assert rows >= values.shape[1]
                    check_demo_ticks(hist.axis(1), "".join(lines[j][left - 1] for j in range(bottom, top - 1, -1)))
                    y = (2 * np.arange(rows)[::-1] + 1) * values.shape[1] // (2 * rows)
                    contents = values[x[None, :], y[:, None]]
                    levels = np.minimum(7, ((contents - values.min()) / (values.max() - values.min()) * 8 + 0.01).astype(int))
                    expected = np.where(contents == 0, " ", np.array(list(".:-=+*#@"))[levels])
                np.testing.assert_array_equal(actual, expected, err_msg=f"{hist.classname} {name}")
            terminal.keys("Left", "Left")
            terminal.wait_for(f"> + {section};1", "Enter open")
            terminal.keys("Down")


def check_single_canvas(folder):
    from array import array
    import ROOT

    ROOT.gROOT.SetBatch(True)
    path = folder / "overlay.root"
    with ROOT.TFile(str(path), "RECREATE"):
        canvas = ROOT.TCanvas("overlay", "Overlay", 700, 500)
        x = array("d", [1, 2, 3])
        lower = ROOT.TGraph(3, x, array("d", [1, 2, 3]))
        upper = ROOT.TGraph(3, x, array("d", [100, 200, 300]))
        lower.SetNameTitle("lower", "Low signal;Time [ns];Signal [mV]")
        upper.SetNameTitle("upper", "High signal;Time [ns];Signal [mV]")
        lower.SetMinimum(0)
        lower.SetMaximum(320)
        lower.Draw("AP")
        upper.Draw("P SAME")
        canvas.Write()
        canvas.Close()

    with viewer_session(folder, path) as terminal:
        keys, wait_for = terminal.keys, terminal.wait_for
        closed = wait_for("> + overlay;1 [TCanvas] (2)", "o upper", "Enter open", absent=("[TGraph]",))
        preview = plot_pane(closed, 104)
        keys("Enter")
        assert plot_pane(wait_for("> - overlay;1", "* lower [TGraph]", "o upper", "Enter close"), 104) == preview
        assert "* lower" in preview and "o upper" in preview, preview
        # The two graphs have the same X values. A separate Y scale for each graph would put the markers on top of each other.
        points = {"*": [], "o": []}
        for row, line in enumerate(preview.splitlines()):
            if re.search(r" [|+:.][ *o]+$", line):
                for column, mark in enumerate(line):
                    if mark in points:
                        points[mark].append((column, row))
        low, high = sorted(points["*"]), sorted(points["o"])
        assert len(low) == len(high) == 3 and len({x for x, y in low}) == 3, preview
        assert all(x1 == x2 and y1 > y2 for (x1, y1), (x2, y2) in zip(low, high)), preview
        assert high[0][1] > high[1][1] > high[2][1], preview
        keys("Right")
        wait_for("overlay;1/lower", "Low signal", "3 points", absent=("o upper",))
        keys("BSpace")
        assert plot_pane(wait_for("> - overlay;1", "o upper"), 104) == preview
        keys("Escape")
        assert plot_pane(wait_for("> + overlay;1", "Enter open", "o upper", absent=("[TGraph]",)), 104) == preview


def check_canvas(folder):
    from PIL import Image

    sample = folder / "browser-demo.root"
    shutil.copyfile(PROJECT / "examples/browser-demo.root", sample)
    check_demo_histograms(folder, sample)
    check_profiles(folder, sample)
    with viewer_session(folder, sample) as terminal:
        keys, wait_for = terminal.keys, terminal.wait_for
        wait_for("+ detector;1 [TCanvas]", "11 points")
        keys("End")
        wait_for("> + unsupported;1")
        # Cancel expansion during a slow preview and move on. The late reply must not open the previous canvas.
        viewer = int((folder / "truecolor.pid").read_text())
        reader, = map(int, Path(f"/proc/{viewer}/task/{viewer}/children").read_text().split())
        os.kill(reader, signal.SIGSTOP)
        try:
            keys("Up")
            wait_for("> + energy_overlay;1", "Reading ROOT data...", "Enter open")
            keys("Enter")
            wait_for("Reading ROOT data...", "Enter close")
            keys("BSpace", "Up")
            wait_for("> + detector;1", "Enter open")
        finally:
            os.kill(reader, signal.SIGCONT)
        wait_for("> + detector;1 [TCanvas] (6)", "Canvas preview", "o profile", "Enter open", absent=("[TPad]", "# pions", "* Pions"))
        keys("Down")
        wait_for("> + energy_overlay;1", "Canvas preview", "* Pions", "o Protons", "Enter open", absent=("[TPad]", "# pions", "o profile"))
        keys("Down")
        wait_for("> + unsupported;1", absent=("[TPad]", "# pions", "Canvas preview"))
        terminal.tmux("resize-window", "-x", "126", "-y", "36")
        wait_for("-" * 42 + "+" + "-" * 83)
        keys("Up", "Enter")
        frame = wait_for("> - energy_overlay;1", "* Pions", "o Protons", "y  Counts per bin", "x  dE/dx [MeV/cm]", "% means a shared cell")
        chart = plot_pane(frame, 126).split("y  Counts per bin\n")[1].split("x  dE/dx")[0]
        # The pion peak must be higher and to the right of the proton peak.
        pion = next((row, line.index("*")) for row, line in enumerate(chart.splitlines()) if "*" in line)
        proton = next((row, line.index("o")) for row, line in enumerate(chart.splitlines()) if "o" in line)
        assert pion[0] < proton[0] and pion[1] > proton[1] and "%" in chart, chart
        keys("BSpace")
        wait_for("> + energy_overlay;1 [TCanvas] (3)", "* Pions", "o Protons", "Enter open", absent=("# pions", "# protons"))
        terminal.tmux("resize-window", "-x", "150", "-y", "40")
        wait_for("-" * 50 + "+" + "-" * 99)
        keys("Up")
        labels = ("* response", "o profile", "* Channel A", "o Channel B")
        closed = wait_for("> + detector;1 [TCanvas] (6)", "Enter open", *labels, absent=("[TPad]",))
        preview = plot_pane(closed, 150)
        keys("S", "Tab", "draft")
        wait_for("Screenshot directory: draft_", absent=("Tab ROOT plot", "ROOT PNG directory"))
        keys("Escape")
        assert wait_for("Enter open", *labels, absent=("Screenshot directory:",)) == closed
        for name in ("detector-browser.png", "detector-browser-2.png"):
            keys("S", "Enter")
            wait_for("Saved ", name, "> + detector;1", *labels, absent=("[TPad]",))
        with Image.open(folder / "detector-browser.png") as image:
            assert image.info["Description"] == closed.rstrip()
            assert image.width % 150 == 0 and image.height % 40 == 0, image.size
        keys("Enter")
        frame = wait_for("> - detector;1 [TCanvas] (6)", "+ spectrum [TPad]", "+ comparison [TPad]", "Enter close", *labels)
        assert plot_pane(frame, 150) == preview
        assert all(label in preview for label in labels), preview
        assert re.search(r"spectrum.*correlation.*waveform", preview), preview
        assert re.search(r"voltage.*calibration.*comparison", preview), preview
        assert preview.index("spectrum") < preview.index("voltage"), preview
        terminal.tmux("resize-window", "-x", "80", "-y", "24")
        compact = plot_pane(wait_for("-" * 26 + "+" + "-" * 53, *labels), 80)
        assert all(label in compact for label in labels), compact
        terminal.tmux("resize-window", "-x", "50", "-y", "15")
        wait_for("Enlarge", absent=("o profile",))
        terminal.tmux("resize-window", "-x", "150", "-y", "40")
        assert plot_pane(wait_for(*labels, absent=("Enlarge",)), 150) == preview
        keys("Enter")
        assert plot_pane(wait_for("> + detector;1 [TCanvas] (6)", "Enter open", *labels, absent=("[TPad]",)), 150) == preview
        keys("Down")
        wait_for("> + energy_overlay;1", "o Protons", absent=("[TPad]", "# pions"))
        keys("Up")
        wait_for("> + detector;1 [TCanvas] (6)", "Enter open", *labels, absent=("[TPad]",))
        keys("Right")
        assert plot_pane(wait_for("> - detector;1", "+ spectrum [TPad]", "Enter close", *labels), 150) == preview
        terminal.tmux("resize-window", "-x", "104", "-y", "28")
        wait_for("-" * 34 + "+" + "-" * 69, "> - detector;1", "Enter close")
        keys("Right")
        wait_for("detector;1/spectrum", "# energy [TH1D]")
        keys("Right")
        spectrum = wait_for("detector;1/spectrum/energy", "Energy spectrum", "40 bins   Entries 2048")
        # The two pads contain different histograms with the same name.
        keys("Down")
        pad = plot_pane(wait_for("detector;1/correlation", "Pad preview", "# energy [TH2D]", "? TLine"), 104)
        assert pad.count("/") > 5 and "Generated energy [GeV]" in pad, pad
        keys("Right")
        linear = wait_for("detector;1/correlation/energy", "COLZ  Energy response", "40x40 bins")
        assert plot_pane(terminal.set_scales("z"), 104) != plot_pane(linear, 104)
        keys("Down")
        notice = wait_for("Display is not currently supported", "Request support on GitHub", absent=("s PNG",))
        assert "TLine" in plot_pane(notice, 104)
        keys("Left", "Left", "Up")
        restored = wait_for("detector;1/spectrum/energy", "40 bins", absent=("Display is not currently supported",))
        assert plot_pane(restored, 104) == plot_pane(spectrum, 104)
        keys("s", "Enter")
        wait_for("Saved ", "energy-terminal.png")
        with Image.open(folder / "energy-terminal.png") as image:
            assert image.info["Title"] == "detector;1/spectrum/energy"
            assert image.info["Description"].rstrip() == plot_pane(spectrum, 104)
        keys("s", "Tab", "Enter")
        wait_for("Saved ", "energy.png", timeout=90)
        with Image.open(folder / "energy.png") as image:
            assert image.info["Title"] == "Energy spectrum"

        # The branch has 350 values in the two bins moved to overflow. Do not clip this count on resize.
        keys("Home", "Down", "Down", "Down", "Down", "Enter")
        wait_for("> - trees;1", "Events;1")
        keys("Right")
        wait_for("7 branches", "n_hits", "hit_energy_GeV")
        keys("Right", "Down", "Down")
        wait_for("Events;1/n_hits", "50 bins", "Values 2048")
        keys("r", "4", "Enter")
        for width in (50, 64, 65, 66, 104):
            terminal.tmux("resize-window", "-x", str(width), "-y", "15")
            split = max(18, width // 3)
            frame = wait_for("-" * split + "+" + "-" * (width - split - 1), "12 bins", "Values 2048")
            assert re.search(r"\b(?:OF|Overflow) 350$", frame.splitlines()[-3]), frame
        terminal.tmux("resize-window", "-x", "150", "-y", "28")
        keys("Down", "Down")
        wait_for("hit_energy_GeV [std::vector<double>]", "Events;1/hit_energy_GeV", "50 bins", "Entries 2048", "Values 7143", "Non-finite 0")
        # A long path must keep the name of the selected member in a narrow window.
        terminal.tmux("resize-window", "-x", "104", "-y", "28")
        keys("Down")
        wait_for("position", "x_mm", "y_mm")
        terminal.tmux("resize-window", "-x", "50", "-y", "15")
        for key, name in (("Right", "x_mm"), ("Down", "y_mm")):
            keys(key)
            frame = wait_for(f"position/{name}", "Values 2048")
            assert frame.splitlines()[2].endswith(f"position/{name}"), frame


def check_startup_directory(folder):
    sample = folder / "axis-demo.root"
    shutil.copyfile(PROJECT / "examples/axis-demo.root", sample)
    with viewer_session(folder, sample) as terminal:
        terminal.wait_for("> + spectra;1 [TDirectory] (2)", "2 objects", "Press Enter or Right", "Enter open", absent=("# energy;1",))
        terminal.tmux("resize-window", "-x", "80", "-y", "24")
        frame = terminal.wait_for("--------------------------+", "> + spectra;1 (2)", "2 objects", absent=("# energy;1",))
        if len(str(folder)) + 1 <= 24 < len(str(sample)):
            lines = frame.splitlines()
            assert lines[3][:26].strip() == str(folder) + "/" and lines[4][:26].strip() == sample.name, frame
        terminal.keys("I")
        terminal.wait_for("Header version")
        terminal.keys("Escape")
        terminal.wait_for("> + spectra;1", absent=("# energy;1",))
        viewer = int((folder / "truecolor.pid").read_text())
        reader, = map(int, Path(f"/proc/{viewer}/task/{viewer}/children").read_text().split())
        for finish_open in (False, True):
            # Hold the reply so every key acts on the same outstanding listing, even on a fast filesystem.
            os.kill(reader, signal.SIGSTOP)
            try:
                terminal.keys("Enter")
                terminal.wait_for("Reading ROOT data...", "Enter close")
                terminal.keys("Left")
                terminal.wait_for("Reading ROOT data...", "Enter open")
                terminal.keys("Enter")
                terminal.wait_for("Reading ROOT data...", "Enter close")
                if not finish_open:
                    terminal.keys("BSpace")
                    terminal.wait_for("Reading ROOT data...", "Enter open")
            finally:
                os.kill(reader, signal.SIGCONT)
            if finish_open:
                terminal.wait_for("> - spectra;1", "# energy;1", "Enter close")
            else:
                terminal.wait_for("> + spectra;1", "Enter open", absent=("Reading ROOT data...", "# energy;1"))
        terminal.keys("Down")
        terminal.wait_for("40 bins")
        terminal.keys("r", "3", "2", "BSpace")
        terminal.wait_for("Rebin group size: 3_")
        terminal.keys("Escape")
        terminal.wait_for("40 bins", absent=("Rebin group size",))
        for back in ("BSpace", "Escape"):
            terminal.keys(back)
            terminal.wait_for("> - spectra;1", "Backspace", "Enter close")
            terminal.keys(back)
            terminal.wait_for("> + spectra;1 (2)", "Enter open", absent=("# energy;1",))
            if back == "BSpace":
                terminal.keys("Enter")
                terminal.wait_for("> - spectra;1", "# energy;1")
                terminal.keys("Down")
                terminal.wait_for("40 bins")


def check_nested_directories(folder):
    import uproot

    sample = folder / "nested.root"
    with uproot.recreate(sample) as root:
        root.mkdir("outer/inner")
        root["outer/inner/note"] = "First cycle"
        root["outer/inner/note"] = "Second cycle"
        root["outer/inner/other"] = "Other object"
        root["outer/extra"] = "Sibling"
        root.mkdir("empty")
        root.mkdir("long_directory_name")
    with viewer_session(folder, sample) as terminal:
        keys, wait_for = terminal.keys, terminal.wait_for
        wait_for("> + outer;1 [TDirectory] (2)", "+ empty;1 [TDirectory] (0)", "2 objects", absent=("inner;1",))
        keys("Enter")
        wait_for("> - outer;1", "+ inner;1 [TDirectory] (3)", "? extra;1", absent=("note;1",))
        keys("Down")
        wait_for(">   + inner;1", "3 objects", "Enter open", absent=("note;1",))
        keys("Down")
        wait_for(">   ? extra;1", absent=("note;1",))
        keys("Up", "Enter")
        wait_for(">   - inner;1", "? note;1", "? note;2", "? other;1", "Enter close")
        keys("Left")
        wait_for(">   + inner;1", "3 objects", absent=("note;1", "note;2", "other;1"))
        keys("Left", "Enter")
        wait_for("> + outer;1", "2 objects", absent=("inner;1", "extra;1"))
        keys("Down")
        wait_for("> + empty;1", "0 objects", "Enter open")
        keys("Enter")
        wait_for("> - empty;1", "0 objects", "Enter close")
        keys("BSpace", "Up", "Enter")
        wait_for("> - outer;1", "+ inner;1", "Enter close")
        # Close the parent before the reader can return the inner directory. Its old rows must stay hidden.
        viewer = int((folder / "truecolor.pid").read_text())
        reader, = map(int, Path(f"/proc/{viewer}/task/{viewer}/children").read_text().split())
        os.kill(reader, signal.SIGSTOP)
        try:
            keys("Down", "Enter")
            wait_for(">   + inner;1", "Reading ROOT data...", "Enter close")
            keys("BSpace", "BSpace", "BSpace", "Down", "Enter")
            wait_for("> + empty;1", "Enter close", absent=("inner;1",))
        finally:
            os.kill(reader, signal.SIGCONT)
        wait_for("> - empty;1", "0 objects", absent=("inner;1", "note;1", "extra;1"))
        terminal.tmux("resize-window", "-x", "50", "-y", "15")
        wait_for("-" * 18 + "+" + "-" * 31, "> - empty;1 (0)", "Enter close")
        keys("End")
        wait_for("> + long_dir… (0)", "0 objects", "Enter open")


if __name__ == "__main__":
    if sys.argv[1:2] == ["--in-pane"]:
        run_in_pane(*sys.argv[2:])
    else:
        with tempfile.TemporaryDirectory() as temporary:
            folder = Path(temporary)
            path = folder / "selection and export.ROOT"
            make_fixture(path)
            for mode in MODES:
                check(folder, path, mode)
                print(f"{mode} passed")
            check_contour_boundaries(folder)
            check_graphs(folder)
            check_projections(folder)
            check_unsupported(folder)
            check_canvas(folder)
            check_single_canvas(folder)
            check_startup_directory(folder)
            check_nested_directories(folder)
