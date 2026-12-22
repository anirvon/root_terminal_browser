"""Render a native ROOT canvas or a terminal frame as PNG data."""

from io import BytesIO
from pathlib import Path
import json
import math
import os
import subprocess
import sys


def terminal_image(frame, foreground):
    import pyte
    from PIL import Image, ImageDraw, ImageFont
    from pyte import graphics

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
        ratio = aspect["ratio"]
        displayed_width = max(1, round((right - left) * height * frame["cell_aspect"]))
        outer_width = max(displayed_width, image.height * ratio)
        outer_height = max(image.height, displayed_width / ratio)
        if aspect["units"]:
            w, h = aspect["units"]
            multiple = math.ceil(max(outer_width / w, outer_height / h))
            outer_width, outer_height = w * multiple, h * multiple
        # Padding and rounding can take the final image over the pixel limit.
        if outer_width * outer_height > 64_000_000 or round(outer_width) * round(outer_height) > 64_000_000:
            raise ValueError("This terminal size and aspect ratio exceed the PNG pixel limit.")
        if displayed_width != image.width:
            image = image.resize((displayed_width, image.height), Image.Resampling.LANCZOS)
        padded = Image.new("RGB", (round(outer_width), round(outer_height)))
        padded.paste(image, ((padded.width - image.width) // 2, (padded.height - image.height) // 2))
        image = padded
    return image, "\n".join(lines)


def canvas_image(request, script):
    from PIL import Image

    if request["canvas_size"] is None:
        raise ValueError("The requested ratio leaves too few pixels for the ROOT axes. Select a less extreme ratio.")

    # ROOT graphics can write native diagnostics and uses process-wide graphics state.
    # Keep its output separate from the reader's JSON stream.
    folder = Path(request["workspace"]).absolute()
    run = subprocess.run([sys.executable, "-c", script], cwd=folder, env=dict(os.environ, TMPDIR=str(folder)),
                         input=json.dumps(request), text=True, capture_output=True)
    path = folder / "canvas.png"
    if run.returncode or not path.is_file():
        details = (run.stderr or run.stdout).strip().splitlines()
        raise ValueError(details[-1] if details else f"ROOT could not write the canvas (exit {run.returncode}).")
    with Image.open(path) as source:
        return source.convert("RGB")


def render_png(request, canvas_script):
    from PIL.PngImagePlugin import PngInfo

    if "frame" in request:
        image, description = terminal_image(request["frame"], request["foreground"])
        title = request["name"]
    else:
        image = canvas_image(request, canvas_script)
        description = request["description"]
        title = (request["graph"] if "graph" in request else request["histogram"])["title"]
    metadata = PngInfo()
    metadata.add_itxt("Title", title)
    metadata.add_itxt("Description", description)
    output = BytesIO()
    image.save(output, format="PNG", pnginfo=metadata)
    return output
