"""Save a native ROOT canvas or rasterize a frame emitted by the terminal viewer."""

from io import BytesIO
from pathlib import Path
import errno
import json
import math
import os
import re
import subprocess
import sys
import tempfile
from fractions import Fraction


def aspect_size(width, height, aspect):
    # Use whole multiples for common ratios. For other ratios, round to the nearest pixel.
    ratio = Fraction(aspect).limit_denominator(128)
    w, h = ratio.numerator, ratio.denominator
    if max(w, h) <= 128 and w > 0 and math.isclose(w / h, aspect, rel_tol=1e-12):
        multiple = math.ceil(max(width / w, height / h))
        return w * multiple, h * multiple
    return round(width), round(height)


def terminal_image(frame, screenshot=False):
    import pyte
    from PIL import Image, ImageDraw, ImageFont
    from pyte import graphics

    foreground = "#e5e5e5"
    if screenshot:
        foreground = os.environ.get("ROOT_BROWSER_SCREENSHOT_FG", foreground)
        if not re.fullmatch(r"#[0-9a-fA-F]{6}", foreground):
            raise ValueError("Set ROOT_BROWSER_SCREENSHOT_FG to a color such as '#21FF21'.")
    screen = pyte.Screen(frame["columns"], frame["rows"])
    pyte.Stream(screen).feed(frame["ansi"])
    try:
        regular = ImageFont.truetype("DejaVuSansMono.ttf", 16)
        bold = ImageFont.truetype("DejaVuSansMono-Bold.ttf", 16)
    except OSError as error:
        raise ValueError("Terminal PNG export needs DejaVu Sans Mono (regular and bold). See docs/manual.md to install the fonts.") from error
    width = round(regular.getlength("M"))
    ascent, descent = regular.getmetrics()
    height = ascent + descent + 1
    left, top, right, bottom = frame["crop"]
    image = Image.new("RGB", ((right - left) * width, (bottom - top) * height))
    # Terminal emulators can customize their defaults and the first 16 colors.
    colors = {name: "#" + graphics.FG_BG_256[code - 30] for code, name in graphics.FG_ANSI.items() if 30 <= code <= 37}
    colors.update({name: "#" + graphics.FG_BG_256[code - 90 + 8] for code, name in graphics.FG_AIXTERM.items() if 90 <= code <= 97})
    tiles = {}
    lines = []
    for y in range(top, bottom):
        row = screen.buffer[y]
        lines.append("".join(row[x].data for x in range(left, right)).rstrip())
        for x in range(left, right):
            cell = row[x]
            if not cell.data:
                continue  # A wide glyph fills this cell from its left neighbor.
            span = 2 if x + 1 < screen.columns and not row[x + 1].data else 1
            key = (cell.data, cell.fg, cell.bg, cell.bold, cell.reverse, span)
            if key not in tiles:
                fg = foreground if cell.fg == "default" else colors.get(cell.fg, "#" + cell.fg)
                bg = "#000000" if cell.bg == "default" else colors.get(cell.bg, "#" + cell.bg)
                if cell.reverse:
                    fg, bg = bg, fg
                tile = Image.new("RGB", (span * width, height), bg)
                if cell.data != " ":
                    ImageDraw.Draw(tile).text((0, ascent), cell.data, fill=fg, font=bold if cell.bold else regular, anchor="ls")
                tiles[key] = tile
            image.paste(tiles[key], ((x - left) * width, (y - top) * height))
    aspect = frame.get("aspect")
    if aspect is not None:
        displayed_width = max(1, round((right - left) * height * frame["cell_aspect"]))
        outer_width = max(displayed_width, image.height * aspect)
        outer_height = max(image.height, displayed_width / aspect)
        if outer_width * outer_height > 64_000_000:
            raise ValueError("This terminal size and aspect ratio exceed the PNG pixel limit.")
        if displayed_width != image.width:
            image = image.resize((displayed_width, image.height), Image.Resampling.LANCZOS)
        padded = Image.new("RGB", aspect_size(outer_width, outer_height, aspect))
        padded.paste(image, ((padded.width - image.width) // 2, (padded.height - image.height) // 2))
        image = padded
    return image, "\n".join(lines)


def canvas_image(request, script):
    from PIL import Image

    aspect = request.get("aspect")
    if aspect is not None:
        long_side = min(4096, max(1350, 256 * max(aspect, 1 / aspect)))
        w, h = (long_side, long_side / aspect) if aspect >= 1 else (long_side * aspect, long_side)
        if min(w, h) < 128:
            raise ValueError("The requested ratio leaves too few pixels for the ROOT axes. Select a less extreme ratio.")
        request["canvas_size"] = aspect_size(w, h, aspect)

    # ROOT graphics can write native diagnostics and uses process-wide graphics state.
    # Keep its output separate from the reader's JSON stream.
    with tempfile.TemporaryDirectory() as folder:
        run = subprocess.run([sys.executable, "-c", script], cwd=folder, input=json.dumps(request), text=True, capture_output=True)
        path = Path(folder) / "canvas.png"
        if run.returncode or not path.is_file():
            details = (run.stderr or run.stdout).strip().splitlines()
            raise ValueError(details[-1] if details else f"ROOT could not write the canvas (exit {run.returncode}).")
        with Image.open(path) as source:
            image = source.convert("RGB")
    if "graph" in request:
        graph = request["graph"]
        count = len(graph["x"])
        if graph["classname"] == "TProfile":
            profile = graph["profile"]
            return image, f"TProfile   Bins {len(profile['edges']) - 1}   Occupied {count}   Entries {profile['entries']:g}"
        points = "1 point" if count == 1 else f"{count} points"
        return image, f"{graph['classname']}   {points}   Non-finite {graph['skipped']}"
    h = request["histogram"]
    if "x_edges" in h:
        stats = f"{len(h['x_edges']) - 1} × {len(h['y_edges']) - 1} bins   Entries {h['entries']:g}"
    else:
        stats = f"{len(h['values'])} bins   Entries {h['entries']:g}   Underflow {h['underflow']:g}   Overflow {h['overflow']:g}"
        if h["finite"] is not None:
            stats += f"   Finite {h['finite']}   Non-finite {h['skipped']}"
    return image, stats


def save_png(request, canvas_script):
    from PIL.PngImagePlugin import PngInfo

    directory = Path(request["directory"]).expanduser().resolve()
    directory.mkdir(parents=True, exist_ok=True)
    if "frame" in request:
        image, description = terminal_image(request["frame"], screenshot=request.get("screenshot", False))
        title = request["name"]
    else:
        image, description = canvas_image(request, canvas_script)
        title = (request["graph"] if "graph" in request else request["histogram"])["title"]
    metadata = PngInfo()
    metadata.add_itxt("Title", title)
    metadata.add_itxt("Description", description)
    output = BytesIO()
    image.save(output, format="PNG", pnginfo=metadata)

    name = request["name"].split("/")[-1]
    name = re.sub(r";\d+$", "", name)
    stem = re.sub(r"[^\w.-]+", "_", name).strip("._")[:60] or "histogram"
    if "frame" in request:
        stem += "-browser" if request.get("screenshot") else "-terminal"
    # Publish the finished image with one filesystem operation on Linux.
    with tempfile.NamedTemporaryFile(dir=directory, prefix=".root-browser-", suffix=".tmp") as staged:
        staged.write(output.getbuffer())
        staged.flush()
        sequence = 1
        while True:
            suffix = "" if sequence == 1 else f"-{sequence}"
            path = directory / f"{stem}{suffix}.png"
            try:
                os.link(staged.name, path)
                return str(path)
            except FileExistsError:
                sequence += 1
            except OSError as error:
                if error.errno not in (errno.EPERM, errno.ENOTSUP, errno.ENOSYS):
                    raise
                # Some mounted filesystems do not support hard links.
                try:
                    handle = path.open("xb")
                except FileExistsError:
                    sequence += 1
                    continue
                try:
                    with handle:
                        handle.write(output.getbuffer())
                except BaseException:
                    path.unlink(missing_ok=True)
                    raise
                return str(path)
