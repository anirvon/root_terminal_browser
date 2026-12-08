"""Read ROOT objects for the terminal browser. Binary histogram arrays follow their JSON header when requested."""

import gc
import json
from queue import Queue
from threading import Event, Thread
import sys
from pathlib import Path


HISTOGRAM_1D = {f"TH1{suffix}" for suffix in "CDFIS"}
HISTOGRAM_2D = {f"TH2{suffix}" for suffix in "CDFIS"}
HISTOGRAM_CLASSES = HISTOGRAM_1D | HISTOGRAM_2D


def send(reply):
    print(json.dumps(reply, allow_nan=False, separators=(",", ":")), flush=True)


def list_objects(obj):
    nodes = []
    if isinstance(obj, uproot.ReadOnlyDirectory):
        for key, classname in obj.classnames(recursive=False, cycle=True).items():
            if classname in ("TDirectory", "TDirectoryFile", "TTree", "TNtuple", "TNtupleD"):
                kind = "container"
            elif classname in HISTOGRAM_CLASSES:
                kind = "histogram"
            else:
                kind = "other"
            nodes.append(dict(key=key, name=key, kind=kind, classname=classname))
        detail = f"{len(nodes)} object" if len(nodes) == 1 else f"{len(nodes)} objects"
    else:
        for index, branch in enumerate(obj.branches):
            kind = "container" if len(branch.branches) else "branch"
            nodes.append(dict(key=index, name=branch.name, kind=kind, classname=branch.typename))
        entries = "entry" if obj.num_entries == 1 else "entries"
        branches = "branch" if len(nodes) == 1 else "branches"
        detail = f"{obj.num_entries} {entries}, {len(nodes)} {branches}"
    return dict(nodes=nodes, detail=detail)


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


def stored_heatmap(obj):
    bins = obj.values(flow=False)
    values = bins.T.ravel()
    if not np.all(np.isfinite(values)):
        raise ValueError("This histogram has a non-finite bin content.")
    # In COLZ a zero bin with a stored error can still contain weighted entries.
    occupied_zeros, zero_errors = [], []
    if obj.weighted and np.any(values == 0):
        errors = obj.errors().T.ravel()
        occupied_zeros = np.flatnonzero((values == 0) & (errors > 0)).tolist()
        zero_errors = errors[occupied_zeros].tolist()
    x_axis, y_axis = obj.axes
    return dict(title=obj.title or obj.name, x_label=x_axis.member("fTitle") or "X", y_label=y_axis.member("fTitle") or "Y",
                z_label=obj.member("fZaxis").member("fTitle") or "Bin content", x_edges=axis_edges(x_axis).tolist(), y_edges=axis_edges(y_axis).tolist(),
                values=values, occupied_zeros=occupied_zeros, zero_errors=zero_errors, entries=obj.member("fEntries"),
                stats=[histogram_statistics(obj, bins, i) for i in (0, 1)], styles=[axis_style(axis) for axis in (x_axis, y_axis, obj.member("fZaxis"))])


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


def numeric_chunks(branch, canceled):
    offsets = branch.entry_offsets
    for start, stop in zip(offsets, offsets[1:]):
        if canceled.is_set():
            raise InterruptedError("Selection changed.")
        data = branch.array(entry_start=start, entry_stop=stop, library="ak", array_cache=None)
        if ak.fields(data):
            raise ValueError(f"This branch contains records ({branch.typename}). Select a numeric branch.")
        values = ak.to_numpy(ak.flatten(data, axis=None))
        if values.dtype.kind not in "biuf":
            raise ValueError(f"This branch contains {branch.typename}. Select a numeric branch.")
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

    if low == high:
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
    send(header)
    try:
        for payload in payloads:
            while payload:
                payload = payload[sys.stdout.buffer.write(payload):]
        sys.stdout.buffer.flush()
    except Exception as error:
        # A partial binary reply ends the stream. The viewer reports the short read.
        raise SystemExit(1) from error


class ContainerCache:
    """Keep the last listed container or the parent of the last plot."""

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
        for key in parent[start:]:
            obj = obj[key]
        self.path, self.container = parent, obj
        return obj if listing or not path else obj[path[-1]]


def handle_request(containers, request, canceled, canvas_script):
    if request["op"] == "save":
        try:
            saved = save_png(request, canvas_script)
        except ModuleNotFoundError as error:
            raise ValueError(f"Missing {error.name}. Run python3 build.py in the project directory. Python: {sys.executable}") from error
        send(dict(saved=saved))
        return

    listing = request["op"] == "list"
    obj = containers.resolve(request["path"], listing)
    if listing:
        send(list_objects(obj))
    elif obj.classname in HISTOGRAM_2D:
        heatmap = stored_heatmap(obj)
        if request.get("format") in ("f64le", "f64le-v2"):
            values = heatmap.pop("values")
            send_arrays(dict(heatmap=heatmap, binary_values=values.size), [values])
        else:
            heatmap["values"] = heatmap["values"].tolist()
            send(dict(heatmap=heatmap))
    elif obj.classname in HISTOGRAM_1D:
        hist = stored_histogram(obj)
        fields = ("edges", "values", "sumw2")
        if request.get("format") == "f64le-v2":
            arrays = [hist[key] for key in fields]
            for key in fields:
                hist[key] = []
            send_arrays(dict(histogram=hist, binary_lengths=[a.size for a in arrays]), arrays)
        else:
            for key in fields:
                hist[key] = hist[key].tolist()
            send(dict(histogram=hist))
    else:
        send(dict(histogram=branch_histogram(obj, canceled)))


def serve(filename, canvas_script):
    try:
        root = uproot.open(Path(filename), object_cache=None, array_cache=None)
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
            except Exception as error:
                send(dict(error=str(error) or type(error).__name__))
            del item
            gc.collect()


if __name__ == "__main__":
    if "save_png" not in globals():
        from export_png import save_png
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
