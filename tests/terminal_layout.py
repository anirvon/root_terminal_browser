"""Check terminal cell positions across plot settings and window sizes."""

from itertools import product
from pathlib import Path
import re
import tempfile
import time

from wcwidth import wcswidth

from terminal_views import MODES, make_fixture, viewer_session


SIZES = [(50, 15), (51, 16), (80, 24), (104, 28), (60, 45), (160, 17)]


def resize(terminal, width, height):
    terminal.tmux("resize-window", "-x", str(width), "-y", str(height))
    if width >= 50 and height >= 15:
        split = max(18, min(width // 3, 50))
        terminal.wait_for("\n" + "-" * split + "+" + "-" * (width - split - 1) + "\n")
    else:
        # tmux can expose the old frame at the new size before the application processes SIGWINCH.
        horizontal = width < 50 or (width == 50 and height < 15)
        vertical = height < 15 or (height == 15 and width < 50)
        deadline = time.monotonic() + 5
        while time.monotonic() < deadline:
            lines = terminal.tmux("capture-pane", "-p").splitlines()
            if len(lines) == height:
                bottom = not horizontal or re.fullmatch(r"-*#+-*", lines[-1]) and len(lines[-1]) == width - vertical
                right = not vertical or all(len(row) == width and row[-1] in "#|" for row in lines[:height - horizontal])
                if bottom and right:
                    return
            time.sleep(0.04)
        raise AssertionError(lines)


def check_frame(frame, width, height, is_map, bins=5):
    lines = frame.splitlines()
    split = max(18, min(width // 3, 50))
    assert len(lines) == height and all(0 <= wcswidth(line) <= width for line in lines), frame
    assert lines[0].strip().startswith("ROOT browser v") and lines[0].endswith("[i] Show stats"), frame
    assert lines[1] == "-" * split + "+" + "-" * (width - split - 1), frame
    assert all("|" in line and wcswidth(line[:line.index("|")]) == split for line in lines[2:-2]), frame
    assert "Objects" in frame and any(line.startswith(">") for line in lines[2:-2]), frame
    plot_keys = ["a aspect", "x/y/z log", "0 linear", "p project", "P profile", "s PNG"] if is_map else [
        "a aspect", "r rebin", "u undo", "U reset", "x/y log", "0 linear", "s PNG"]
    if width < len("|".join(plot_keys)):
        plot_keys[0], plot_keys[plot_keys.index("0 linear")] = "a ratio", "0 lin"
    assert [pair.strip() for pair in lines[-2].split("|")] == plot_keys, frame
    footer = ["Arrows browse", "I info"]
    if width >= 60:
        footer.append("S screenshot")
    assert [pair.strip() for pair in lines[-1].split("|")] == [*footer, "q quit"], frame
    if is_map:
        assert "6x4 bins" in lines[-3], frame
    else:
        assert f"{bins} bins" in lines[-4] and "Underflow" in lines[-3], frame
    x_title = next(i for i, line in enumerate(lines[2:-2], 2) if line[split + 1:].lstrip().startswith("x "))
    bottom = x_title - 2
    marks = re.search(r" (\+[+:.-]+)$", lines[bottom][split + 1:])
    assert marks, frame
    spine, right = (split + 1 + pos for pos in marks.span(1))
    left = spine + 1
    assert lines[bottom + 1][spine:right].strip(), frame
    title = re.search(r"\S.*\S", lines[x_title][split + 1:])
    assert title and abs(2 * (split + 1) + sum(title.span()) - spine - right) <= 1, frame
    top = bottom
    while top > 2 and lines[top - 1][spine:left] in {"|", "+", ":", "."}:
        top -= 1
    assert bottom - top >= 2 and lines[top - 1][split + 1:].lstrip().startswith("y "), frame
    if is_map:
        assert lines[x_title + 1][split + 1:].lstrip().startswith("z "), frame
        for line in lines[top:bottom]:
            assert re.fullmatch(r"([.\-:=+*#@])\1", line[right + 1:right + 3]), frame
    return left, right, top, bottom


def check_overlay(off, on, bounds, is_map):
    left, right, top, bottom = bounds
    expected = right - left >= 12 and bottom - top >= (6 if is_map else 3)
    old, new = off.splitlines(), on.splitlines()
    assert len(old) == len(new) and new[0] == old[0].replace("Show stats", "Hide stats"), on
    borders = []
    for row in range(1, len(old)):
        if top <= row < bottom:
            assert old[row][:left] == new[row][:left] and old[row][right:] == new[row][right:], on
            border = re.search(r"\+-{4,}\+", new[row][left:right])
            if border:
                borders.append((row, border.span()))
        else:
            assert old[row] == new[row], on
    if expected:
        assert len(borders) == 2 and borders[0][1] == borders[1][1], on
        (first, (start, stop)), (last, _) = borders
        assert (start == 0 or left + stop == right) and (first == top or last == bottom - 1), on
        assert last - first + 1 == min(7 if is_map else 5, bottom - top), on
        for row in range(top, bottom):
            if first <= row <= last:
                assert old[row].ljust(right)[:left + start] == new[row].ljust(right)[:left + start], on
                assert old[row][left + stop:] == new[row][left + stop:], on
            else:
                assert old[row] == new[row], on
        for row in new[first + 1:last]:
            assert row[left + start] == "|" and row[left + stop - 1] == "|", on
        assert re.search(r"\b(?:Entries|N)\s+(?:25|276)\b", new[first + 1][left + start:left + stop]), on
        if stop - start >= 18:
            fields = ["Mean x", "Std Dev x", "Mean y", "Std Dev y"] if is_map else ["Mean", "Std Dev"]
            for label, row in zip(fields, new[first + 2:last]):
                assert label in row[left + start:left + stop], on
    else:
        assert old[1:] == new[1:], on


def check_settings(terminal, size, is_map):
    width, height = size
    split = max(18, min(width // 3, 50))
    rule = "-" * split + "+" + "-" * (width - split - 1)
    axes = "xyz" if is_map else "xy"
    names = ("X", "Y", "Bin content") if is_map else ("first", "Bin content")
    resize(terminal, width, height)
    terminal.wait_for(rule, "6x4 bins" if is_map else "5 bins")
    for aspect in ("auto", "1:1", "16:9"):
        terminal.keys("0", "a", aspect)
        terminal.wait_for("Aspect W:H or auto", aspect + "_")
        terminal.keys("Enter")
        terminal.wait_for("[i] Show stats", absent=("Aspect W:H",))
        previous = (False,) * len(axes)
        for scales in product((False, True), repeat=len(axes)):
            keys = [axis for axis, last, now in zip(axes, previous, scales) if last != now]
            if keys:
                terminal.set_scales(*keys)
            previous = scales
            labels = [f"{axis}  {name}" for axis, name in zip(axes, names)]
            state = f"{width}x{height}, {'TH2D' if is_map else 'TH1D'}, aspect={aspect}, log={scales}"
            try:
                off = terminal.wait_for(rule, "[i] Show stats", "Arrows browse", *labels)
                bounds = check_frame(off, width, height, is_map)
                if size == (50, 15) and aspect == "auto" and not any(scales):
                    left, _, top, _ = bounds
                    assert off.splitlines()[top][split + 1:left - 1].strip() == ("8" if is_map else "9"), off
                terminal.keys("i")
                on = terminal.wait_for(rule, "[i] Hide stats", "Arrows browse", *labels)
                check_overlay(off, on, bounds, is_map)
                terminal.keys("i")
                terminal.wait_for("[i] Show stats")
            except Exception as error:
                raise AssertionError(state) from error


def check_dialogs(terminal):
    for key, title, controls in [("r", "Rebin group size", "Enter apply"), ("a", "Aspect W:H", "Enter apply"),
                                 ("s", "Terminal PNG directory", "Tab ROOT plot"), ("S", "Screenshot directory", "Enter save")]:
        terminal.keys(key)
        terminal.wait_for(title)
        for small in [(49, 15), (80, 14)]:
            resize(terminal, *small)
            lines = terminal.wait_for(title, controls).splitlines()
            assert len(lines) == small[1] and any("#" in line for line in lines[-2:]), lines
            resize(terminal, 50, 15)
            lines = terminal.wait_for(title, controls).splitlines()
            assert title in lines[-1] and controls in lines[-2] and "[i]" not in lines[0], lines
        if key == "s":
            terminal.tmux("send-keys", "-l", "/long/path" * 5 + "/測定")
            line = terminal.wait_for("/測定_").splitlines()[-1]
            assert "Terminal PNG directory: ..." in line and line.endswith("/測定_") and wcswidth(line) <= 49, line
        terminal.keys("Escape")
        terminal.wait_for("Arrows browse", absent=(title,))


def check_font_zoom(terminal):
    import pyte

    resize(terminal, 50, 15)
    reference = terminal.wait_for("5 bins", "Arrows browse").splitlines()
    for width, height in [(24, 8), (12, 4)]:
        resize(terminal, width, height)
        terminal.wait_for("> # first")
        columns, rows = width - 1, height - 1
        thumb_width = max(1, columns * columns // 50)
        thumb_height = max(1, rows * rows // 15)
        expected = [line.ljust(50)[-columns:] + ("#" if i >= rows - thumb_height else "|")
                    for i, line in enumerate(reference[-rows:])]
        expected.append("-" * (columns - thumb_width) + "#" * thumb_width)
        terminal.keys(*(["S-Right"] * 50 + ["S-Down"] * 15))
        terminal.wait_for("\n".join(expected))
        styled = pyte.Screen(width, height)
        capture = terminal.tmux("capture-pane", "-p", "-e").rstrip("\n").replace("\n", "\r\n")
        pyte.Stream(styled).feed(capture)
        assert styled.buffer[rows][columns - 1].reverse and not styled.buffer[rows][0].reverse
        assert styled.buffer[rows - 1][columns].reverse and not styled.buffer[0][columns].reverse

        # Drag both thumbs from the far corner to the origin. SGR mouse coordinates start at one.
        def mouse(code, x, y, action="M"):
            terminal.tmux("send-keys", "-l", f"\x1b[<{code};{x};{y}{action}")

        mouse(0, columns, height)
        mouse(32, 1, height)
        mouse(0, 1, height, "m")
        mouse(0, width, rows)
        mouse(32, width, 1)
        mouse(0, width, 1, "m")
        origin = "#" * thumb_width + "-" * (columns - thumb_width)
        terminal.wait_for("Shift+arrow"[:columns - 1], origin)
        mouse(0, columns, height)  # One page of horizontal scrolling.
        mouse(0, columns, height, "m")
        terminal.wait_for(absent=(origin,))
        mouse(64, 1, height)  # Wheel up over the bottom bar moves left.
        terminal.keys(*(["S-Left"] * 50 + ["S-Right"] * 20))
        start = 20 * (columns - thumb_width) // (50 - columns)
        panned = "-" * start + "#" * thumb_width + "-" * (columns - thumb_width - start)
        terminal.wait_for(panned)
        terminal.keys("Down")
        terminal.keys(*(["S-Up"] * 15))
        terminal.wait_for("response;1", panned)
        terminal.keys(*(["S-Left"] * 50))
        terminal.keys("Up")
        terminal.wait_for("> # first")

    # The selection moves before the reader replies. Reveal the bin count to verify that rebinning is available.
    terminal.keys(*(["S-Right"] * 20 + ["S-Down"] * 15 + ["S-Up"]))
    terminal.wait_for("5 bins")
    terminal.keys("r")
    terminal.wait_for("Rebin grou")
    terminal.keys("2")
    terminal.wait_for("2_")
    terminal.keys("Enter")
    resize(terminal, 50, 15)
    terminal.wait_for("2 bins")
    terminal.keys("u")
    terminal.wait_for("5 bins")


def check_long_labels(folder):
    import numpy as np
    import uproot
    from uproot.writing.identify import to_TAxis, to_TH1x

    directory = folder / ("a" * 64) / ("b" * 64)
    directory.mkdir(parents=True)
    path = directory / "測定.root"
    name = "energy_測定" * 6
    x_label = "Measured energy [GeV] " + "測定 " * 12 + "X-END"
    y_label = "Weighted entries " + "per energy interval " * 3 + "Y-END"
    with uproot.recreate(path) as root:
        root[name] = to_TH1x(name, "Energy spectrum", np.array([0.1, 1., 4., 0.3], dtype=np.float32), 5, 5, 5, 4, 4, None,
                             to_TAxis("xaxis", x_label, 2, 1, 3), fYaxis=to_TAxis("yaxis", y_label, 1, 0, 1))
    with viewer_session(folder, path) as terminal:
        terminal.wait_for("2 bins", timeout=60)
        for width, height in [(50, 15), (80, 24), (160, 45)]:
            resize(terminal, width, height)
            split = max(18, min(width // 3, 50))
            frame = terminal.wait_for("-" * split + "+" + "-" * (width - split - 1), "2 bins", "x  Measured", "y  Weighted")
            lines = frame.splitlines()
            if width == 50:
                assert any("..." in line and "測定.root" in line.split("|")[0] for line in lines), frame
            assert len(lines) == height and all(wcswidth(line) <= width for line in lines), frame
            assert all("|" in line and wcswidth(line[:line.index("|")]) == split for line in lines[2:-2]), frame
            assert "Underflow" in lines[-3] and "Arrows browse" in lines[-1], frame
            if width >= 80:
                assert "Underflow 0.1   Overflow 0.3" in lines[-3], frame
        terminal.keys("I")
        terminal.wait_for(x_label, y_label, "Header version")
        terminal.keys("Escape")
        terminal.wait_for("Arrows browse")


def check_sparse_histogram(folder):
    import numpy as np
    import uproot

    path = folder / "peaks.root"
    counts = np.zeros(13)
    counts[-1] = 17
    with uproot.recreate(path) as root:
        root["peak"] = counts, np.arange(14.)
    with viewer_session(folder, path) as terminal:
        terminal.wait_for("13 bins", "Entries 17")
        for width, height in [(104, 28), (50, 15)]:
            resize(terminal, width, height)
            off = terminal.wait_for("13 bins", "Show stats")
            left, right, top, bottom = check_frame(off, width, height, False, bins=13)
            lines = off.splitlines()
            bars = [(x, y) for y in range(top, bottom) for x in range(left, right) if lines[y][x] == "#"]
            expected = [x for x in range(left, right) if (x - left + 0.5) / (right - left) >= 12 / 13]
            assert bars == [(x, y) for y in range(top, bottom) for x in expected], off
            terminal.keys("i")
            on = terminal.wait_for("Hide stats", "Entries 17")
            lines = on.splitlines()
            assert any(re.search(r"\|\s*Entries\s+17\s*\|", row[left:right]) for row in lines[top:bottom]), on
            assert all(lines[y][x] == "#" for x, y in bars), on
            terminal.keys("i")
            terminal.wait_for("Show stats")


def main():
    with tempfile.TemporaryDirectory() as temp:
        folder = Path(temp)
        path = folder / "views.root"
        make_fixture(path)
        for mode in MODES:
            with viewer_session(folder, path, mode) as terminal:
                terminal.wait_for("5 bins", timeout=60)
                check_dialogs(terminal)
                check_font_zoom(terminal)
                for is_map in (False, True):
                    if is_map:
                        terminal.keys("Down")
                        terminal.wait_for("6x4 bins")
                    for size in SIZES:
                        check_settings(terminal, size, is_map)
            print(f"{mode} layout checks passed.", flush=True)
        check_long_labels(folder)
        check_sparse_histogram(folder)


if __name__ == "__main__":
    main()
