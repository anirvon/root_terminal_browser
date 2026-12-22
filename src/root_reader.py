"""Read ROOT objects for the terminal browser. Binary arrays follow their JSON header when requested."""

from collections import Counter
import gc
import json
from queue import Queue
from threading import Event, Thread
import sys
from pathlib import Path


HISTOGRAM_1D = {f"TH1{suffix}" for suffix in "CDFIS"}
HISTOGRAM_2D = {f"TH2{suffix}" for suffix in "CDFIS"}
HISTOGRAM_CLASSES = HISTOGRAM_1D | HISTOGRAM_2D
GRAPH_CLASSES = {"TGraph", "TGraphErrors", "TGraphAsymmErrors", "TProfile"}
GRAPH_ARRAYS = ("x", "y", "ex_low", "ex_high", "ey_low", "ey_high")
DRAWING_GROUPS = {"TCanvas", "TPad", "TMultiGraph"}
DIRECTORY_CLASSES = {"TDirectory", "TDirectoryFile"}
FILE_GROUPS = DIRECTORY_CLASSES | {"TTree", "TNtuple", "TNtupleD"}


class UnsupportedObject(ValueError):
    """The browser cannot display this object type or storage format."""


def send(reply):
    print(json.dumps(reply, ensure_ascii=False, allow_nan=False, separators=(",", ":")), flush=True)


def object_kind(classname):
    if classname in DRAWING_GROUPS:
        return "container"
    if classname in HISTOGRAM_CLASSES:
        return "histogram"
    if classname in GRAPH_CLASSES:
        return "graph"
    return "other"


def drawing_members(obj):
    field = "fGraphs" if obj.classname == "TMultiGraph" else "fPrimitives"
    if not obj.has_member(field):
        raise UnsupportedObject(f"Cannot read the members of this {obj.classname}.")
    return obj.member(field) or ()


def drawing_nodes(obj, limit=None):
    nodes = []
    for index, item in enumerate(drawing_members(obj)):
        if len(nodes) == limit:
            break
        if item is None:
            continue
        classname = item.classname
        name = item.member("fName", none_if_missing=True)
        # ROOT stores its display palette in the canvas list. Keep the original indices for object lookup.
        if classname == "TObjArray" and name in ("ListOfColors", "CurrentColorPalette"):
            continue
        if not name or (classname == "TLegend" and name == "TPave"):
            name = "Graph" if obj.classname == "TMultiGraph" else classname
        nodes.append(dict(key=index, name=name, kind=object_kind(classname), classname=classname))
    counts = Counter(node["name"] for node in nodes)
    for node in nodes:
        if counts[node["name"]] > 1:
            node["name"] += f" {node['key'] + 1}"
    return nodes


def directory_keys(directory):
    # Uproot has no public index for TKeys. Its name lookup treats a literal "/" as a directory separator.
    return directory._keys


def list_objects(obj):
    if isinstance(obj, uproot.ReadOnlyDirectory):
        nodes = []
        for index, key in enumerate(directory_keys(obj)):
            classname = key.classname()
            kind = "container" if classname in FILE_GROUPS else object_kind(classname)
            node = dict(key=index, name=key.name(cycle=True), kind=kind, classname=classname)
            if classname in DIRECTORY_CLASSES:
                try:
                    # Read only the direct keys. len(directory) also counts keys in subdirectories.
                    node["object_count"] = len(directory_keys(key.get()))
                except Exception:
                    # Keep the parent usable. Report the read error when the user opens this directory.
                    pass
            nodes.append(node)
        noun = "object"
    elif obj.classname in DRAWING_GROUPS:
        nodes = drawing_nodes(obj)
        noun = "graph" if obj.classname == "TMultiGraph" else "object"
    else:
        nodes = []
        for index, branch in enumerate(obj.branches):
            kind = "container" if len(branch.branches) else "branch"
            nodes.append(dict(key=index, name=branch.name, kind=kind, classname=branch.typename))
        entries = "entry" if obj.num_entries == 1 else "entries"
        branches = "branch" if len(nodes) == 1 else "branches"
        return dict(nodes=nodes, detail=f"{obj.num_entries} {entries}, {len(nodes)} {branches}")
    return dict(nodes=nodes, detail=f"1 {noun}" if len(nodes) == 1 else f"{len(nodes)} {noun}s")


def axis_edges(axis):
    edges = axis.edges()
    if len(edges) < 2 or not np.all(np.isfinite(edges)) or not np.all(edges[1:] > edges[:-1]):
        raise ValueError("This histogram has invalid bin edges.")
    return edges


def axis_style(axis):
    bits = axis.member("@fBits")
    return dict(divisions=axis.member("fNdivisions"), more_log=bool(bits & (1 << 23)), plain_log=bool(bits & (1 << 17)))


def axis_statistics(mean, variance):
    if not np.isfinite(variance):
        return None
    std_dev = float(np.sqrt(max(variance, 0)))
    if np.isfinite(float(mean)) and np.isfinite(std_dev):
        return dict(mean=float(mean), std_dev=std_dev)
    return None


def histogram_statistics(obj, values, index):
    total = obj.member("fTsumw")
    coord = "xy"[index]
    if total != 0:
        mean = obj.member("fTsumw" + coord) / total
        return axis_statistics(mean, obj.member("fTsumw" + coord + "2") / total - mean * mean)
    if obj.member("fEntries") == 0:
        return axis_statistics(0, 0)
    # ROOT reconstructs statistics from regular bins when the saved sum of weights is zero.
    weights = values.astype(np.longdouble, copy=False)
    if weights.ndim == 2:
        weights = weights.sum(axis=1 - index)
    total = weights.sum()
    if total == 0:
        return axis_statistics(0, 0)
    edges = obj.axes[index].edges().astype(np.longdouble)
    centers = (edges[:-1] + edges[1:]) / 2
    mean = weights @ centers / total
    return axis_statistics(mean, weights @ ((centers - mean) ** 2) / total)


def stored_heatmap(obj, projection=False):
    # Uproot indexes by X, Y. In the ROOT buffer X varies fastest, with flow cells on all four sides.
    cells = obj.values(flow=True).T
    bins = cells[1:-1, 1:-1]
    values = bins.ravel()
    if not np.all(np.isfinite(values)):
        raise ValueError("This histogram has a non-finite bin content.")
    sumw2 = np.asarray(obj.member("fSumw2")) if obj.weighted else np.empty(0)
    if sumw2.size and sumw2.size != cells.size:
        sumw2 = np.empty(0)
    # In COLZ a zero bin with a stored error can still contain weighted entries.
    occupied_zeros, zero_errors = [], []
    if sumw2.size:
        variances = sumw2.reshape(cells.shape)[1:-1, 1:-1]
        occupied = (bins == 0) & (variances > 0) & np.isfinite(variances)
        occupied_zeros = np.flatnonzero(occupied).tolist()
        zero_errors = np.sqrt(variances[occupied]).tolist()
    x_axis, y_axis = obj.axes
    z_axis = obj.member("fZaxis")
    heatmap = dict(title=obj.title or obj.name, x_label=x_axis.member("fTitle") or "X", y_label=y_axis.member("fTitle") or "Y",
                   z_label=z_axis.member("fTitle") or "Bin content", x_edges=axis_edges(x_axis).tolist(), y_edges=axis_edges(y_axis).tolist(),
                   values=values, occupied_zeros=occupied_zeros, zero_errors=zero_errors, entries=obj.member("fEntries"),
                   stats=[histogram_statistics(obj, bins.T, i) for i in (0, 1)], styles=[axis_style(axis) for axis in (x_axis, y_axis, z_axis)])
    if projection:
        # Save Y underflow and overflow rows, then X underflow and overflow columns. A regular band never uses a corner.
        flows = np.concatenate((cells[0, 1:-1], cells[-1, 1:-1], cells[1:-1, 0], cells[1:-1, -1]))
        heatmap.update(flows=flows if np.any(flows) else flows[:0], sumw2=sumw2, is_float=obj.classname == "TH2F")
        for field, member in (("total_weight", "fTsumw"), ("total_weight_squared", "fTsumw2")):
            total = obj.member(member, none_if_missing=True)
            if total is not None and np.isfinite(total):
                heatmap[field] = total
    return heatmap


def stored_histogram(obj):
    values = obj.values(flow=True)
    if not np.all(np.isfinite(values)):
        raise ValueError("This histogram has a non-finite bin content.")
    sumw2 = np.asarray(obj.member("fSumw2"))
    if sumw2.size not in (0, values.size) or not np.all(np.isfinite(sumw2)):
        raise ValueError("This histogram has an invalid variance array.")
    return dict(title=obj.title or obj.name, x_label=obj.axis().member("fTitle") or obj.name,
                y_label=obj.member("fYaxis").member("fTitle") or "Bin content",
                edges=axis_edges(obj.axis()), values=values[1:-1], entries=obj.member("fEntries"),
                underflow=float(values[0]), overflow=float(values[-1]), sumw2=sumw2,
                stats=histogram_statistics(obj, values[1:-1], 0), styles=[axis_style(obj.axis()), axis_style(obj.member("fYaxis"))])


def profile_statistics(obj, edges, centers, weights):
    axis = obj.axis()
    ranged = axis.member("@fBits") & (1 << 11)  # TAxis::kAxisRange
    if obj.member("fTsumw") and not ranged:
        return [histogram_statistics(obj, weights[1:-1], i) for i in (0, 1)]

    # TProfile::GetStats uses the raw sums of w*y and w*y*y when it must recompute the moments.
    if ranged:
        bins = slice(axis.member("fFirst"), axis.member("fLast") + 1)
    elif obj.member("fStatOverflows", none_if_missing=True) == 1:
        bins = slice(None)
    else:
        bins = slice(1, -1)
    weights = weights[bins]
    total = weights.sum()
    if total == 0:
        return [axis_statistics(0, 0), axis_statistics(0, 0)]
    half = (edges[-1] - edges[0]) / (2 * len(centers))
    x = np.r_[edges[0] - half, centers, edges[-1] + half][bins]
    (sums,) = obj.base(uproot.models.TArray.Model_TArray)
    mean_x = weights @ x / total
    mean_y = np.asarray(sums)[bins].sum() / total
    return [axis_statistics(mean_x, weights @ ((x - mean_x) ** 2) / total),
            axis_statistics(mean_y, np.asarray(obj.member("fSumw2"))[bins].sum() / total - mean_y * mean_y)]


def stored_profile(obj):
    x_axis, y_axis = obj.axis(), obj.member("fYaxis")
    edges = axis_edges(x_axis)
    centers = 0.5 * edges[:-1] + 0.5 * edges[1:]
    weights = np.asarray(obj.member("fBinEntries"))
    cells = len(edges) + 1
    if obj.member("fNcells") != cells or weights.size != cells or len(obj.member("fSumw2")) != cells or len(obj.member("fBinSumw2")) not in (0, cells):
        raise ValueError("The profile arrays do not match the bin count.")
    # A populated bin can have a mean of zero. Only the sum of weights identifies a defined mean.
    occupied = weights[1:-1] != 0
    with np.errstate(invalid="ignore", divide="ignore", over="ignore"):
        errors = obj.errors(error_mode=obj.member("fErrorMode"))[occupied]
        means = obj.values()[occupied]
    if not np.all(np.isfinite(weights[1:-1])) or not np.all(np.isfinite(means)) or not np.all(np.isfinite(errors)):
        raise ValueError("This profile has a non-finite weight, mean or error.")
    zeros = np.zeros_like(means)
    return dict(classname=obj.classname, title=obj.title or obj.name, x_label=x_axis.member("fTitle") or "X",
                y_label=y_axis.member("fTitle") or "Mean Y", styles=[axis_style(x_axis), axis_style(y_axis)],
                x=centers[occupied], y=means, ex_low=zeros, ex_high=zeros, ey_low=errors, ey_high=errors, skipped=0,
                profile=dict(edges=edges.tolist(), entries=obj.member("fEntries")), stats=profile_statistics(obj, edges, centers, weights))


def stored_graph(obj):
    if obj.classname == "TProfile":
        return stored_profile(obj)
    count = obj.member("fNpoints")
    if count <= 0:
        raise ValueError("This graph has no points.")
    x, y = obj.member("fX"), obj.member("fY")
    if x.shape != (count,) or y.shape != (count,):
        raise ValueError("The graph coordinates do not match the point count.")
    finite = np.isfinite(x) & np.isfinite(y)
    skipped = count - np.count_nonzero(finite)
    if skipped == count:
        raise ValueError(f"No finite points in this graph ({count} skipped).")
    if skipped:
        x, y = x[finite], y[finite]

    def errors(member):
        values = obj.member(member)
        if values.shape != (count,):
            raise ValueError("The graph error array does not match the point count.")
        if skipped:
            values = values[finite]
        if not np.all(np.isfinite(values)) or np.any(values < 0):
            raise ValueError("This graph has an invalid error bar.")
        return values

    # ROOT can save axis titles in a frame histogram or in the semicolon fields of the title.
    title, *labels = obj.member("fTitle").split(";")
    graph = dict(classname=obj.classname, title=title or obj.member("fName") or obj.classname, x=x, y=y, skipped=skipped)
    frame = obj.member("fHistogram", none_if_missing=True)
    axes = [frame.member("fXaxis"), frame.member("fYaxis")] if frame is not None else []
    if axes:
        graph["styles"] = [axis_style(axis) for axis in axes]
    for i, letter in enumerate("xy"):
        axis_title = axes[i].member("fTitle") if axes else ""
        label = labels[i] if i < len(labels) else ""
        graph[f"{letter}_label"] = axis_title or label or letter.upper()
        if obj.classname == "TGraphErrors":
            graph[f"e{letter}_low"] = graph[f"e{letter}_high"] = errors(f"fE{letter.upper()}")
        elif obj.classname == "TGraphAsymmErrors":
            for side in ("low", "high"):
                graph[f"e{letter}_{side}"] = errors(f"fE{letter.upper()}{side}")
    graph["stats"] = [axis_statistics(v.mean(dtype=np.longdouble), v.var(dtype=np.longdouble)) for v in (x, y)]
    return graph


def json_plot(kind, plot):
    for key, values in plot.items():
        if isinstance(values, np.ndarray):
            plot[key] = values.tolist()
    return {kind: plot}


def pad_bounds(pad, parent):
    # The saved coordinates are fractions of the parent pad, measured from its lower left corner.
    x, y, width, height = (pad.member(key) for key in ("fXlowNDC", "fYlowNDC", "fWNDC", "fHNDC"))
    if not (0 <= x < x + width <= 1.000001 and 0 <= y < y + height <= 1.000001):
        raise ValueError("Invalid pad bounds.")
    left, bottom, right, top = parent
    x0, y0 = left + x * (right - left), bottom + y * (top - bottom)
    return [x0, y0, min(right, x0 + width * (right - left)), min(top, y0 + height * (top - bottom))]


def preview_plot(item, cells):
    if item.classname in HISTOGRAM_CLASSES or item.classname == "TProfile":
        # Check the dimensions before uproot constructs the axis edges or copies bin contents.
        size = 1
        for axis in item.axes:
            bins = int(axis.member("fNbins"))
            if bins < 1:
                raise ValueError("Empty histogram axis.")
            size *= bins + 2
        values, = item.base(uproot.models.TArray.Model_TArray)
        if size != item.member("fNcells") or size != len(values) or not np.isfinite(item.member("fEntries")):
            raise ValueError("Invalid histogram data.")
    else:
        size = int(item.member("fNpoints"))
    if not 0 < size <= cells:
        raise ValueError("Plot exceeds the canvas preview limit.")
    if item.classname in GRAPH_CLASSES:
        kind, plot = "graph", stored_graph(item)
    elif item.classname in HISTOGRAM_1D:
        kind, plot = "histogram", stored_histogram(item)
    else:
        kind, plot = "heatmap", stored_heatmap(item)
    return json_plot(kind, plot), plot["title"], cells - size


def canvas_preview(canvas, nodes, cells=250_000, objects=512, depth=16):
    """Build a bounded preview. Keep all objects available through the ordinary navigator."""
    pads, omitted = [], []

    def visit(pad, name, bounds, nodes, depth):
        layers, missing, children, legends = [], [], [], []
        by_object = {}
        titles = set()
        logs = [bool(pad.member("fLog" + axis, none_if_missing=True)) for axis in "xyz"]

        def collect(group, nodes):
            nonlocal cells, objects
            members = drawing_members(group)
            for node in nodes:
                item, classname = members[node["key"]], node["classname"]
                if not objects:
                    omitted.append(classname)
                    break
                objects -= 1
                try:
                    if classname == "TPad":
                        children.append((item, node["name"]))
                    elif classname == "TMultiGraph" and group.classname != "TMultiGraph":
                        titles.add(item.member("fTitle").split(";", 1)[0])
                        collect(item, drawing_nodes(item, objects + 1))
                    elif classname == "TLegend":
                        legends.append(item)
                    elif classname == "TLine" and not item.member("@fBits") & (1 << 14):  # TLine::kLineNDC
                        coords = [item.member(key) for key in ("fX1", "fY1", "fX2", "fY2")]
                        if not np.all(np.isfinite(coords)):
                            raise ValueError("Invalid line coordinates.")
                        layers.append(dict(name=node["name"], line=coords))
                    elif classname in GRAPH_CLASSES or classname in HISTOGRAM_CLASSES:
                        data, plot_title, cells = preview_plot(item, cells)
                        titles.add(plot_title)
                        layer = dict(name=node["name"], **data)
                        layers.append(layer)
                        by_object[id(item)] = layer
                    elif classname == "TPaveText" and item.member("fName") == "title" and item.member("@fBits") & 1:
                        # ROOT owns the title box. Report it if it contains anything besides a plot title.
                        lines = item.member("fLines")
                        if len(lines) != 1 or lines[0].member("fTitle") not in titles:
                            missing.append(classname)
                    elif classname != "TFrame":
                        missing.append(classname)
                except Exception:
                    # A corrupt primitive must not prevent access to other plots or the pad listing.
                    omitted.append(classname)

        collect(pad, nodes)
        for legend in legends:
            try:
                # Two objects can have the same name. Use the saved object reference for each label.
                unmatched = False
                for entry in drawing_members(legend):
                    layer = by_object.get(id(entry.member("fObject")))
                    if layer is None:
                        unmatched = True
                    else:
                        layer["name"] = entry.member("fLabel") or layer["name"]
                if unmatched:
                    missing.append("TLegend")
            except Exception:
                missing.append("TLegend")
        if layers or not children:
            pads.append(dict(name=name, bounds=bounds, log=logs, layers=layers, omitted=missing))
        else:
            omitted.extend(missing)
        for child, child_name in children:
            if not depth or not objects:
                omitted.append("TPad")
                continue
            try:
                visit(child, child_name, pad_bounds(child, bounds), drawing_nodes(child, objects + 1), depth - 1)
            except Exception:
                omitted.append("TPad")

    title = canvas.member("fTitle", none_if_missing=True) if canvas.classname == "TCanvas" else None
    visit(canvas, title or canvas.member("fName"), [0., 0., 1., 1.], nodes, depth)
    return dict(pads=pads, omitted=omitted)


def numeric_chunks(branch, canceled):
    offsets = branch.entry_offsets
    for start, stop in zip(offsets, offsets[1:]):
        if canceled.is_set():
            raise InterruptedError("Selection changed.")
        data = branch.array(entry_start=start, entry_stop=stop, library="ak", array_cache=None)
        if ak.fields(data):
            raise UnsupportedObject(f"This branch contains records ({branch.typename}). Select a numeric branch.")
        values = ak.to_numpy(ak.flatten(data, axis=None))
        if values.dtype.kind not in "biuf":
            raise UnsupportedObject(f"This branch contains {branch.typename}. Select a numeric branch.")
        finite = np.isfinite(values)
        yield values[finite], len(values) - np.count_nonzero(finite)


def branch_histogram(branch, canceled, cache_bytes=64 * 1024**2):
    low, high = np.inf, -np.inf
    filled = skipped = 0
    mean = np.longdouble(0)
    chunks = []
    for values, invalid in numeric_chunks(branch, canceled):
        if values.size:
            low = min(low, float(np.min(values)))
            high = max(high, float(np.max(values)))
            mean += (np.mean(values, dtype=np.longdouble) - mean) * values.size / (filled + values.size)
            if chunks is not None:
                cache_bytes -= sys.getsizeof(values) + 8
                if cache_bytes >= 0:
                    chunks.append(values)
                else:
                    chunks = None
        filled += values.size
        skipped += invalid
    if not filled:
        raise ValueError(f"No finite numeric values in {branch.num_entries} entries ({skipped} non-finite values).")

    if values.dtype.kind != "f" and max(abs(low), abs(high)) < 2**52:
        # Use whole widths to prevent false peaks. A double can represent half-integer edges in this range.
        span = int(high - low)
        width = 1 if span < 100 else span // 50 + 1
        edges = low + np.arange(span // width + 2) * width - 0.5
    elif low == high:
        padding = max(0.5, abs(low) * 0.01)
        limit = float(np.finfo(np.float64).max)
        edges = np.array([max(-limit, low - padding), min(limit, high + padding)])
    else:
        # Interpolate without subtracting opposite extremes. Remove edges that round to the same double.
        mix = np.linspace(0, 1, 51, dtype=np.longdouble)
        edges = np.unique(np.asarray((1 - mix) * np.longdouble(low) + mix * np.longdouble(high), dtype=np.float64))
    counts = np.zeros(len(edges) - 1, dtype=np.int64)
    squared_deviations = np.longdouble(0)
    second_pass = chunks if chunks is not None else (values for values, _ in numeric_chunks(branch, canceled))
    for values in second_pass:
        if canceled.is_set():
            raise InterruptedError("Selection changed.")
        counts += np.histogram(values, bins=edges)[0]
        squared_deviations += np.sum((values.astype(np.longdouble) - mean) ** 2)
    return dict(title=branch.name, x_label=branch.name, y_label="Values per bin", edges=edges.tolist(), values=counts.tolist(),
                entries=branch.num_entries, finite=filled, skipped=skipped, stats=axis_statistics(mean, squared_deviations / filled))


def read_requests(requests):
    # Each request has its own cancellation flag. A later selection can stop a
    # basket scan even when both input lines arrive in one pipe read.
    active = Event()
    try:
        for line in sys.stdin:
            request = json.loads(line)
            if request["op"] == "cancel":
                active.set()
            else:
                active = Event()
                requests.put((request, active))
                del request
            del line
    finally:
        requests.put(None)


def send_arrays(header, arrays):
    # Prepare every buffer before the header commits the reader to its byte count.
    payloads = [memoryview(np.ascontiguousarray(values, dtype="<f8")).cast("B") for values in arrays]
    send_payloads(header, payloads)


def send_payloads(header, payloads):
    send(header)
    try:
        for payload in payloads:
            while payload:
                payload = payload[sys.stdout.buffer.write(payload):]
        sys.stdout.buffer.flush()
    except Exception as error:
        # A partial binary reply ends the stream. The viewer reports the short read.
        raise SystemExit(1) from error


def read_drawing(key):
    # TCanvas::Streamer writes the TPad base first, then window settings. Only the pad holds plotted objects.
    class Model_TCanvas(uproot.model.Model):
        def read_members(self, chunk, cursor, context, file):
            if self.num_bytes is None or self.is_memberwise:
                raise UnsupportedObject("This canvas has an unsupported storage format.")
            end = self.cursor.index + self.num_bytes
            pad = file.class_named("TPad").read(chunk, cursor, context, file, self.file, self.parent, concrete=self.concrete)
            if not cursor.index <= end <= chunk.stop:
                raise ValueError("This canvas has an invalid byte count.")
            self._bases.append(pad)
            cursor.move_to(end)

    # The TVirtualPad base contains display attributes and a TQObject with no data on disk.
    # Skip it and unsupported graph payloads by byte count, only while reading this drawing.
    classes = key.file.custom_classes
    if classes is None:
        return key.get()
    overrides = {name: uproot.model.unknown_class(name) for name in ("TVirtualPad", "TGraphPolar", "TGraphMultiErrors")}
    overrides["TCanvas"] = Model_TCanvas
    saved = {name: classes.get(name) for name in overrides}
    try:
        classes.update(overrides)
        return key.get()
    finally:
        for name, model in saved.items():
            if model is None:
                classes.pop(name, None)
            else:
                classes[name] = model


def open_child(parent, key):
    if isinstance(parent, uproot.ReadOnlyDirectory):
        entry = directory_keys(parent)[key] if isinstance(key, int) else parent.key(key)
        return read_drawing(entry) if entry.classname() in DRAWING_GROUPS else entry.get()
    return drawing_members(parent)[key] if parent.classname in DRAWING_GROUPS else parent[key]


class ContainerCache:
    """Keep one directory, tree, branch or drawing while the user browses its contents."""

    def __init__(self, root):
        self.root = root
        self.path = ()
        self.container = root

    def resolve(self, path, listing):
        path = tuple(path)
        parent = path if listing else path[:-1]
        if parent[:len(self.path)] == self.path:
            obj, start = self.container, len(self.path)
        else:
            obj, start = self.root, 0
        # A canvas already contains all its pads. Cache it while the user moves between its children.
        while start < len(parent) and getattr(obj, "classname", None) not in DRAWING_GROUPS:
            obj = open_child(obj, parent[start])
            start += 1
        self.path, self.container = parent[:start], obj
        for key in path[start:]:
            obj = open_child(obj, key)
        return obj


def handle_request(containers, request, canceled, canvas_script):
    if request["op"] == "save":
        directory = str(Path(request["directory"]).expanduser().resolve())
        directory.encode("utf-8")  # Never replace a byte in the output path with a question mark.
        try:
            png = render_png(request, canvas_script).getbuffer()
        except ModuleNotFoundError as error:
            raise ValueError(f"Missing {error.name}. Run python3 build.py in the project directory. Python: {sys.executable}") from error
        send_payloads(dict(directory=directory, png_bytes=len(png)), [png])
        return

    listing = request["op"] in ("list", "canvas")
    obj = containers.resolve(request["path"], listing)
    if listing:
        result = list_objects(obj)
        if request["op"] == "canvas" and obj.classname in ("TCanvas", "TPad"):
            try:
                result["canvas"] = canvas_preview(obj, result["nodes"])
            except Exception:
                result["canvas"] = dict(pads=[], omitted=[obj.classname])
        send(result)
    elif obj.classname in GRAPH_CLASSES:
        graph = stored_graph(obj)
        if request.get("format") == "f64le-v2":
            arrays = [graph.pop(key, ()) for key in GRAPH_ARRAYS]
            send_arrays(dict(graph=graph, binary_lengths=[len(values) for values in arrays]), arrays)
        else:
            send(json_plot("graph", graph))
    elif obj.classname in HISTOGRAM_2D:
        projection = request.get("format") == "f64le-v2" and request.get("projection", False)
        heatmap = stored_heatmap(obj, projection)
        if projection:
            values, flows, sumw2 = (heatmap.pop(key) for key in ("values", "flows", "sumw2"))
            send_arrays(dict(heatmap=heatmap, binary_values=values.size, projection_lengths=[flows.size, sumw2.size]), [values, flows, sumw2])
        elif request.get("format") in ("f64le", "f64le-v2"):
            values = heatmap.pop("values")
            send_arrays(dict(heatmap=heatmap, binary_values=values.size), [values])
        else:
            send(json_plot("heatmap", heatmap))
    elif obj.classname in HISTOGRAM_1D:
        hist = stored_histogram(obj)
        fields = ("edges", "values", "sumw2")
        if request.get("format") == "f64le-v2":
            arrays = [hist[key] for key in fields]
            for key in fields:
                hist[key] = []
            send_arrays(dict(histogram=hist, binary_lengths=[a.size for a in arrays]), arrays)
        else:
            send(json_plot("histogram", hist))
    else:
        send(dict(histogram=branch_histogram(obj, canceled)))


def serve(filename, canvas_script):
    try:
        root = uproot.open(Path(filename), object_cache=None, array_cache=None, custom_classes=dict(uproot.classes))
    except Exception as error:
        raise ValueError(f"Not a readable ROOT file: {filename} ({error})") from error
    with root:
        try:
            listing = dict(list_objects(root), root_version=root.file.root_version)
        except Exception as error:
            raise ValueError(f"Not a readable ROOT file: {filename} ({error})") from error
        # Keep imported modules out of later scans. Collect only after request objects are out of scope.
        gc.collect()
        gc.freeze()
        requests = Queue()
        Thread(target=read_requests, args=(requests,), daemon=True).start()
        send(listing)
        del listing
        containers = ContainerCache(root)
        while (item := requests.get()) is not None:
            try:
                handle_request(containers, *item, canvas_script)
            except UnsupportedObject as error:
                send(dict(error=str(error), unsupported=True))
            except Exception as error:
                send(dict(error=str(error) or type(error).__name__))
            del item
            gc.collect()


if __name__ == "__main__":
    # Uproot stores each invalid UTF-8 byte as a lone surrogate. Let the UTF-8 encoder replace it with "?" in all replies.
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    if "render_png" not in globals():
        from export_png import render_png
    try:
        import awkward as ak
        import numpy as np
        import uproot
    except ImportError as error:
        send(dict(error=f"Cannot load the ROOT reader ({error}). Install requirements.txt in the active Python environment."))
        sys.exit(1)
    try:
        script = sys.argv[2] if len(sys.argv) > 2 else Path(__file__).with_name("root_canvas.py").read_text()
        serve(sys.argv[1], script)
    except Exception as error:
        send(dict(error=str(error) or type(error).__name__))
        sys.exit(1)
