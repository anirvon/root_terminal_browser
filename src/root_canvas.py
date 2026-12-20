"""Draw one ROOT canvas in a batch process with its own ROOT graphics state."""

from array import array
from bisect import bisect_right
import json
import math
import sys

import numpy as np


def visible_edges(edges, axis):
    # Keep the visible part of a bin that crosses zero on a logarithmic axis.
    first = bisect_right(edges, axis["low"]) - 1
    return first, array("d", [axis["low"], *edges[first + 1:]])


def positions(values, axis):
    values = np.asarray(values, dtype=np.longdouble)
    low, high = np.longdouble(axis["low"]), np.longdouble(axis["high"])
    if low == high:
        return np.full(values.shape, 0.5)
    if axis["log"]:
        if high / 2 <= low:
            return np.log1p((values - low) / low) / np.log1p((high - low) / low)
        return (np.log(values) - np.log(low)) / (np.log(high) - np.log(low))
    return (values - low) / (high - low)


def corner_bins(edges, axis, frame, origins, size, pixels):
    # Sample one point per canvas pixel across the box at each end of this axis.
    boundaries = positions(edges[1:-1], axis)
    count = max(1, round(size * pixels))
    offsets = (np.arange(count) + 0.5) * size / count
    return [np.searchsorted(boundaries, (origin + offsets - frame[0]) / (frame[1] - frame[0]), side="right") for origin in origins]


def stats_origin(canvas, x, y, axes, bins, width, height):
    left, right = canvas.GetLeftMargin(), 1.0 - canvas.GetRightMargin()
    bottom, top = canvas.GetBottomMargin(), 1.0 - canvas.GetTopMargin()
    xs, ys = (left + 0.01, right - 0.01 - width), (bottom, top - height)
    corners = [(1, 1), (0, 1), (0, 0), (1, 0)]
    if bins is None:
        # Count graph points under each candidate box.
        px = left + (right - left) * positions(x, axes[0])
        py = bottom + (top - bottom) * positions(y, axes[1])
        scores = [np.count_nonzero((px >= xs[i]) & (px <= xs[i] + width) & (py >= ys[j]) & (py <= ys[j] + height)) for i, j in corners]
    elif bins.ndim == 1:
        # Measure the bar area under each box. A peak can be narrower than one pixel.
        px = left + (right - left) * positions(x, axes[0])
        axis = axes[1]
        baseline = bottom + (top - bottom) * positions(max(0., axis["low"]), axis)
        py = bottom + (top - bottom) * positions(np.maximum(bins, axis["low"]), axis)

        def overlap(start, end, origins, size):
            return [np.maximum(0., np.minimum(end, origin + size) - np.maximum(start, origin)) for origin in origins]

        dx = overlap(px[:-1], px[1:], xs, width)
        dy = overlap(np.minimum(py, baseline), np.maximum(py, baseline), ys, height)
        scores = [dx[i] @ dy[j] for i, j in corners]
    else:
        xbins = corner_bins(x, axes[0], (left, right), xs, width, canvas.GetWw())
        ybins = corner_bins(y, axes[1], (bottom, top), ys, height, canvas.GetWh())
        scores = [np.count_nonzero(bins[np.ix_(ybins[j], xbins[i])]) for i, j in corners]
    i, j = corners[int(np.argmin(scores))]
    return xs[i], ys[j]


def draw_graph(ROOT, graph, axes):
    x, y = np.asarray(graph["x"], dtype=np.float64), np.asarray(graph["y"], dtype=np.float64)
    visible = np.ones(len(x), dtype=bool)
    if axes[0]["log"]:
        visible &= x > 0
    if axes[1]["log"]:
        visible &= y > 0
    x, y = x[visible], y[visible]
    count = len(x)
    if not count:
        raise ValueError("No visible points on the selected axes.")

    def errors(*keys):
        return [np.asarray(graph[key], dtype=np.float64)[visible] for key in keys]

    if graph["classname"] == "TGraphAsymmErrors":
        points = ROOT.TGraphAsymmErrors(count, x, y, *errors("ex_low", "ex_high", "ey_low", "ey_high"))
    elif graph["classname"] in ("TGraphErrors", "TProfile"):
        # Draw only occupied profile bins. Keep their errors and any means equal to zero.
        points = ROOT.TGraphErrors(count, x, y, *errors("ex_low", "ey_low"))
    else:
        points = ROOT.TGraph(count, x, y)
    points.SetMarkerStyle(20)
    points.Draw("P")
    # Keep the graph alive until ROOT writes the canvas.
    return points, x, y


def draw(request):
    import ROOT

    ROOT.PyConfig.IgnoreCommandLineOptions = True
    ROOT.gROOT.SetBatch(True)
    is_graph = "graph" in request
    h = request["graph"] if is_graph else request["histogram"]
    axes = request["axes"]
    is_map = len(axes) == 3
    name = request["name"].rsplit("/", 1)[-1].rsplit(";", 1)[0]
    aspect = request.get("aspect")
    width, height = request.get("canvas_size", (1350, 825))
    canvas = ROOT.TCanvas("root_browser_canvas", "", width, height)
    canvas.SetCanvasSize(width, height)
    canvas.SetLogx(axes[0]["log"])
    canvas.SetLogy(axes[1]["log"])
    if is_graph:
        hist = ROOT.TH2D(name, "", 1, axes[0]["low"], axes[0]["high"], 1, axes[1]["low"], axes[1]["high"])
    elif is_map:
        ix, xe = visible_edges(h["x_edges"], axes[0])
        iy, ye = visible_edges(h["y_edges"], axes[1])
        nx, ny = len(xe) - 1, len(ye) - 1
        hist = ROOT.TH2D(name, "", nx, xe, ny, ye)
        contents = np.frombuffer(hist.GetArray(), dtype="float64", count=hist.GetNcells()).reshape(ny + 2, nx + 2)
        stride = len(h["x_edges"]) - 1
        contents[1:-1, 1:-1] = np.reshape(h["values"], (-1, stride))[iy:, ix:]
        for index, error in zip(h["occupied_zeros"], h.get("zero_errors", [])):
            row, col = divmod(index, stride)
            if row >= iy and col >= ix:
                hist.SetBinError(col - ix + 1, row - iy + 1, error)
        canvas.SetRightMargin(0.16)
        canvas.SetLogz(axes[2]["log"])
        # Use the same eight Cividis colors as the terminal. See THIRD_PARTY_NOTICES.md.
        colors = ["#00224e", "#213b6e", "#4c556c", "#6c6e72", "#8e8978", "#b1a570", "#d9c55c", "#fee838"]
        palette = array("i", [ROOT.TColor.GetColor(color) for color in colors])
        ROOT.gStyle.SetPalette(len(palette), palette)
    else:
        ix, xe = visible_edges(h["edges"], axes[0])
        nx = len(xe) - 1
        hist = ROOT.TH1D(name, "", nx, xe)
        contents = np.frombuffer(hist.GetArray(), dtype="float64", count=nx + 2)
        contents[:] = [h["underflow"], *h["values"][ix:], h["overflow"]]
        if h["sumw2"]:
            hist.Sumw2()
            variances = np.frombuffer(hist.GetSumw2().GetArray(), dtype="float64", count=nx + 2)
            variances[:] = [h["sumw2"][0], *h["sumw2"][ix + 1:]]

    if aspect is not None:
        # Equal horizontal and vertical margin fractions give the data frame the same ratio as the PNG.
        canvas.SetTopMargin(canvas.GetLeftMargin())
        canvas.SetBottomMargin(canvas.GetRightMargin())
    hist.SetDirectory(0)
    hist.SetStats(False)
    hist.SetTitle(h["title"])
    if not is_graph:
        hist.SetEntries(h["entries"] if h.get("finite") is None else h["finite"])
    hist.GetXaxis().CenterTitle()
    # Leave room for the intermediate log labels below the frame on either scale.
    hist.GetXaxis().SetTitleOffset(1.3 * hist.GetXaxis().GetTitleOffset())
    for index, (letter, axis, style) in enumerate(zip("xyz", (hist.GetXaxis(), hist.GetYaxis(), hist.GetZaxis()), h["styles"])):
        axis.SetTitle(h[f"{letter}_label"])
        axis.SetNdivisions(style["divisions"])
        more_labels = style["more_log"]
        if index < len(axes) and axes[index]["log"]:
            low, high = axes[index]["low"], axes[index]["high"]
            more_labels |= high / low <= 10 or math.ceil(math.log10(low)) >= math.floor(math.log10(high))
        axis.SetMoreLogLabels(more_labels)
        axis.SetNoExponent(style["plain_log"])
    if is_graph:
        hist.Draw("AXIS")
        points, x, y = draw_graph(ROOT, h, axes)
    else:
        low, high = axes[-1]["low"], axes[-1]["high"]
        if low == high:
            pad = abs(low) * 0.05 or 0.5
            low, high = low - pad, high + pad
        elif not is_map and not axes[1]["log"] and high > 0 and contents[1:-1].max() == high:
            margin = ROOT.gStyle.GetHistTopMargin()
            high = min(sys.float_info.max, high + (margin * high - margin * low))
        hist.SetMinimum(low)
        hist.SetMaximum(high)
        if is_map:
            hist.SetContour(len(palette))
        hist.Draw("COLZ" if is_map else "HIST")
    stats = request["stats_box"]
    if stats:
        # Use the same statistics as the terminal even if log axes required clipping bins.
        width, height = 0.225, 0.038 * len(stats["fields"])
        if is_graph:
            left, bottom = stats_origin(canvas, x, y, axes, None, width, height)
        elif is_map:
            visible = contents[1:-1, 1:-1]
            filled = visible > 0 if axes[2]["log"] else visible != 0
            if not axes[2]["log"] and hist.GetSumw2N():
                errors2 = np.frombuffer(hist.GetSumw2().GetArray(), dtype="float64", count=hist.GetNcells()).reshape(ny + 2, nx + 2)
                filled |= errors2[1:-1, 1:-1] > 0
            left, bottom = stats_origin(canvas, xe, ye, axes, filled, width, height)
        else:
            # The native histogram can have extra space above the maximum.
            frame_axes = (axes[0], dict(axes[1], low=low, high=high))
            left, bottom = stats_origin(canvas, xe, None, frame_axes, contents[1:-1], width, height)
        box = ROOT.TPaveStats(left, bottom, left + width, bottom + height, "brNDC")
        box.SetFillColor(ROOT.gStyle.GetStatColor())
        box.SetTextFont(ROOT.gStyle.GetStatFont())
        box.SetTextColor(ROOT.gStyle.GetStatTextColor())
        box.SetBorderSize(1)
        box.SetOptStat(1110)
        for label, value in stats["fields"]:
            box.AddText(f"{label} = {value}")
        box.Draw()
    canvas.Update()
    canvas.Print("canvas.png")
    canvas.Close()


if __name__ == "__main__":
    try:
        draw(json.load(sys.stdin))
    except (ImportError, OSError) as error:
        sys.exit(f"Cannot load ROOT graphics ({error}). Run python3 build.py --with-root in the project directory.")
