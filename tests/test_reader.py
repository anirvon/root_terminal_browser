import json
import importlib.util
import io
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from threading import Event
from unittest.mock import patch

import awkward as ak
import numpy as np
import uproot
from uproot.writing.identify import to_TAxis, to_TH1x, to_TH2x

from input_integrity import unchanged_input


def load_reader():
    spec = importlib.util.spec_from_file_location("root_reader", Path(__file__).resolve().parents[1] / "src/root_reader.py")
    reader = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(reader)
    reader.np, reader.ak, reader.uproot = np, ak, uproot
    return reader


class ReaderTest(unittest.TestCase):
    def test_heatmap_projection_arrays_and_flow_order(self):
        cells = np.arange(20, dtype=np.float32).reshape(4, 5)
        variances = np.square(cells.ravel(), dtype=np.float64)
        cells[2, 2] = 0.  # A bin with cancelling weights still has a nonzero error.
        x = to_TAxis("xaxis", "Energy", 3, 0, 9, np.array([0., 1., 4., 9.]))
        y = to_TAxis("yaxis", "Time", 2, 1, 8, np.array([1., 2., 8.]))
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "projection.root"
            with uproot.recreate(path) as root:
                root["weighted"] = to_TH2x("weighted", "Timing", cells.ravel(), 17, 45, 583, 0, 0, 0, 0, 0, variances, x, y)
                root["plain"] = np.ones((3, 2)), np.arange(4.), np.arange(3.)
            script = Path(__file__).resolve().parents[1] / "src/root_reader.py"
            commands = [dict(op="plot", path=[key], format="f64le-v2", projection=True) for key in ("weighted;1", "plain;1")]
            commands.append(dict(op="plot", path=["weighted;1"], format="f64le-v2"))
            with unchanged_input(path):
                data = "".join(json.dumps(cmd) + "\n" for cmd in commands).encode()
                run = subprocess.run([sys.executable, script, path], input=data, stdout=subprocess.PIPE, check=True, timeout=30)
            stream = io.BytesIO(run.stdout)
            self.assertIn("nodes", json.loads(stream.readline()))
            header = json.loads(stream.readline())
            self.assertEqual(header["binary_values"], 6)
            self.assertEqual(header["projection_lengths"], [10, 20])
            heatmap = header["heatmap"]
            self.assertTrue(heatmap["is_float"])
            self.assertEqual((heatmap["total_weight"], heatmap["total_weight_squared"]), (45., 583.))
            self.assertEqual((heatmap["occupied_zeros"], heatmap["zero_errors"]), ([4], [12.]))
            self.assertNotIn("sumw2", heatmap)
            self.assertNotIn("flows", heatmap)
            for array in ([6, 7, 8, 11, 0, 13], [1, 2, 3, 16, 17, 18, 5, 10, 9, 14], variances):
                self.assertEqual(stream.read(8 * len(array)), np.asarray(array, dtype="<f8").tobytes())
            plain = json.loads(stream.readline())
            self.assertEqual(plain["projection_lengths"], [0, 0])
            self.assertFalse(plain["heatmap"]["is_float"])
            self.assertEqual(stream.read(48), np.ones(6, dtype="<f8").tobytes())
            legacy = json.loads(stream.readline())
            self.assertNotIn("projection_lengths", legacy)
            self.assertNotIn("total_weight", legacy["heatmap"])
            self.assertEqual(stream.read(), cells[1:-1, 1:-1].astype("<f8").tobytes())

    def test_directory_counts_include_only_direct_keys(self):
        reader = load_reader()
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "folders.root"
            with uproot.recreate(path) as root:
                root.mkdir("empty")
                root["plots/nested/one"] = "first"
                root["plots/nested/two"] = "second"
                root["plots/data"] = "old"
                root["plots/data"] = "new"
                root["note"] = "description"
            with unchanged_input(path), uproot.open(path, object_cache=None) as root:
                empty, plots, note = reader.list_objects(root)["nodes"]
                self.assertEqual(empty["object_count"], 0)
                self.assertEqual(plots["object_count"], 3)
                self.assertNotIn("object_count", note)
                cache = reader.ContainerCache(root)
                contents = reader.list_objects(cache.resolve([plots["key"]], listing=True))["nodes"]
                self.assertEqual([node["name"] for node in contents], ["nested;1", "data;1", "data;2"])
                self.assertEqual(contents[0]["object_count"], 2)
                self.assertEqual([str(cache.resolve([plots["key"], node["key"]], listing=False)) for node in contents[1:]], ["old", "new"])
                with patch.object(uproot.reading.ReadOnlyKey, "get", side_effect=OSError("Unreadable directory")):
                    unavailable = reader.list_objects(root)["nodes"]
                self.assertEqual([node["name"] for node in unavailable], ["empty;1", "plots;1", "note;1"])
                self.assertTrue(all("object_count" not in node for node in unavailable))

    def test_cached_and_streamed_branches_give_the_same_histogram(self):
        reader = load_reader()
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "branch.root"
            with uproot.recreate(path) as root:
                tree = root.mktree("T", {"x": "float64"})
                for values in ([1., 3., np.inf], [-4., 2., 1.]):
                    tree.extend({"x": np.array(values)})
            with uproot.open(path) as root, patch.object(reader, "numeric_chunks", wraps=reader.numeric_chunks) as scan:
                branch = root["T/x"]
                cached = reader.branch_histogram(branch, Event())
                self.assertEqual(scan.call_count, 1)
                scan.reset_mock()
                self.assertEqual(reader.branch_histogram(branch, Event(), cache_bytes=0), cached)
                self.assertEqual(scan.call_count, 2)

    def test_only_the_current_container_is_reused(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "cycles.root"
            with uproot.recreate(path) as root:
                for name in ("old", "new"):
                    root.mktree("events", {name: "float64", "channel": "int32"})
            with uproot.open(path, object_cache=None, array_cache=None) as root:
                cache = load_reader().ContainerCache(root)
                first = cache.resolve(["events;1"], listing=True)
                self.assertIs(cache.resolve(["events;1", 0], listing=False), first.branches[0])
                self.assertIs(cache.resolve(["events;1", 1], listing=False), first.branches[1])
                self.assertEqual(cache.resolve(["events;2", 0], listing=False).name, "new")
                self.assertEqual(cache.resolve(["events;1", 0], listing=False).name, "old")
                self.assertIsNot(cache.container, first)

    def test_root_objects_and_branch_counts(self):
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "test file.ROOT"
            edges = np.array([0.0, 1.0, 4.0, 9.0])
            contents = np.array([2.0, -3.5, 5.0, 1.25, 4.0])
            axis = to_TAxis("xaxis", "Energy [GeV]", 3, 0, 9, edges, fNdivisions=-504)
            hist = to_TH1x("energy", "Energy spectrum", contents, 12, 4, 4, 7, 17, contents**2, axis)
            with uproot.recreate(path) as root:
                root["plots/h"] = hist
                root["plots/h"] = hist
                tree = root.mktree("T", {"scalar": "float64", "array": "2 * int32", "hits": "var * float64", "label": "string"})
                for _ in range(2):
                    tree.extend({"scalar": np.array([0, 3, np.inf]), "array": np.array([[1, 2], [3, 4], [5, 6]]),
                                 "hits": ak.Array([[2.5, np.nan], [], [2.5]]), "label": ["a", "b", "c"]})
                root.mktree("Empty", {"x": "float64"})
                y_axis = to_TAxis("yaxis", "Time [ns]", 2, 1, 8, np.array([1., 2., 8.]))
                z_axis = to_TAxis("zaxis", "Sum of weights", 1, 0, 1)
                plane = np.full((4, 5), 1000.)
                plane[1:-1, 1:-1] = [[-1, 0, 3], [10, 20, 30]]
                root["map"] = to_TH2x("map", "Timing", plane.ravel(), 17, 0, 0, 0, 0, 0, 0, 0, np.ones(20), axis, y_axis, z_axis)
                for suffix, dtype in [("C", np.int8), ("S", np.int16), ("I", np.int32), ("F", np.float32)]:
                    bins = contents.astype(dtype)
                    root[f"variants/h{suffix}"] = to_TH1x("h", "Spectrum", bins, 12, 4, 4, 7, 17, contents**2, axis)
                    cells = np.zeros((4, 5), dtype=dtype)
                    cells[1:-1, 1:-1] = [[-1, 0, 3], [10, 20, 30]]
                    root[f"variants/m{suffix}"] = to_TH2x("m", "Timing", cells.ravel(), 17, 0, 0, 0, 0, 0, 0, 0, np.ones(20), axis, y_axis, z_axis)

            reader = Path(__file__).resolve().parents[1] / "src" / "root_reader.py"
            with unchanged_input(path), subprocess.Popen([sys.executable, reader, path], stdin=subprocess.PIPE, stdout=subprocess.PIPE) as proc:
                def reply():
                    return json.loads(proc.stdout.readline())

                def request(op, *keys, **options):
                    proc.stdin.write(json.dumps(dict(op=op, path=keys, **options)).encode() + b"\n")
                    proc.stdin.flush()
                    return reply()

                try:
                    header = reply()
                    self.assertRegex(header["root_version"], r"^\d+\.\d+/\d+")
                    nodes = header["nodes"]
                    self.assertEqual([n["name"] for n in nodes], ["plots;1", "T;1", "Empty;1", "map;1", "variants;1"])
                    self.assertEqual([n.get("object_count") for n in nodes], [2, None, None, None, 8])
                    self.assertEqual((nodes[3]["classname"], nodes[3]["kind"]), ("TH2D", "histogram"))
                    variants = request("list", "variants;1")["nodes"]
                    self.assertEqual({n["classname"] for n in variants}, {f"TH{dim}{suffix}" for dim in (1, 2) for suffix in "CSIF"})
                    for node in variants:
                        with self.subTest(classname=node["classname"]):
                            self.assertEqual(node["kind"], "histogram")
                            result = request("plot", "variants;1", node["key"], format="f64le")
                            if node["classname"].startswith("TH1"):
                                h = result["histogram"]
                                self.assertEqual(h["values"], [-3.5, 5, 1.25] if node["classname"] == "TH1F" else [-3, 5, 1])
                                self.assertEqual([h["underflow"], h["overflow"]], [2, 4])
                                self.assertEqual(h["sumw2"], (contents**2).tolist())
                                packet = request("plot", "variants;1", node["key"], format="f64le-v2")
                                self.assertEqual(packet["binary_lengths"], [4, 3, 5])
                                for field, size in zip(("edges", "values", "sumw2"), packet["binary_lengths"]):
                                    self.assertEqual(packet["histogram"][field], [])
                                    self.assertEqual(proc.stdout.read(8 * size), np.asarray(h[field], dtype="<f8").tobytes())
                            else:
                                self.assertEqual(result["binary_values"], 6)
                                self.assertEqual(result["heatmap"]["occupied_zeros"], [1])
                                self.assertEqual(result["heatmap"]["zero_errors"], [1.])
                                self.assertEqual(proc.stdout.read(48), np.array([-1, 0, 3, 10, 20, 30], dtype="<f8").tobytes())
                    heatmap = request("plot", "map;1")["heatmap"]
                    binary = request("plot", "map;1", format="f64le")
                    self.assertEqual(binary["binary_values"], 6)
                    self.assertEqual(binary["heatmap"], {key: value for key, value in heatmap.items() if key != "values"})
                    self.assertEqual(proc.stdout.read(48), np.asarray(heatmap["values"], dtype="<f8").tobytes())
                    for stats, centers, weights in zip(heatmap.pop("stats"), ([0.5, 2.5, 6.5], [1.5, 5.0]), ([9, 20, 33], [2, 60])):
                        mean = np.average(centers, weights=weights)
                        self.assertAlmostEqual(stats["mean"], mean)
                        self.assertAlmostEqual(stats["std_dev"], np.sqrt(np.average((np.array(centers) - mean) ** 2, weights=weights)))
                    self.assertEqual([s["divisions"] for s in heatmap.pop("styles")], [-504, 510, 510])
                    self.assertEqual(heatmap, dict(title="Timing", x_label="Energy [GeV]", y_label="Time [ns]", z_label="Sum of weights",
                                                   x_edges=edges.tolist(), y_edges=[1, 2, 8], values=[-1, 0, 3, 10, 20, 30],
                                                   occupied_zeros=[1], zero_errors=[1.], entries=17))
                    self.assertEqual([n["name"] for n in request("list", "plots;1")["nodes"]], ["h;1", "h;2"])
                    plot = request("plot", "plots;1", "h;2")["histogram"]
                    self.assertEqual(plot["values"], [-3.5, 5, 1.25])
                    self.assertEqual(plot["edges"], edges.tolist())
                    self.assertEqual(plot["x_label"], "Energy [GeV]")
                    self.assertEqual((plot["entries"], plot["underflow"], plot["overflow"]), (12, 2, 4))
                    self.assertEqual(plot["sumw2"], (contents**2).tolist())
                    self.assertEqual(plot["stats"], dict(mean=1.75, std_dev=np.sqrt(17 / 4 - 1.75**2)))
                    branches = {n["name"]: n["key"] for n in request("list", "T;1")["nodes"]}
                    self.assertIn("numeric branch", request("plot", "T;1", branches["label"])["error"])
                    self.assertIn("No finite", request("plot", "Empty;1", 0)["error"])
                    scalar = request("plot", "T;1", branches["scalar"])["histogram"]
                    self.assertEqual(scalar["values"], [2] + [0] * 48 + [2])
                    self.assertEqual(scalar["skipped"], 2)
                    self.assertEqual(scalar["stats"], dict(mean=1.5, std_dev=1.5))
                    fixed = request("plot", "T;1", branches["array"])["histogram"]
                    self.assertEqual(fixed["edges"], [0.5, 1.5, 2.5, 3.5, 4.5, 5.5, 6.5])
                    self.assertEqual(fixed["values"], [2] * 6)
                    jagged = request("plot", "T;1", branches["hits"])["histogram"]
                    self.assertEqual(jagged["values"], [4])
                    self.assertEqual(jagged["stats"], dict(mean=2.5, std_dev=0.0))
                    self.assertEqual((jagged["entries"], jagged["finite"], jagged["skipped"]), (6, 4, 2))
                finally:
                    proc.stdin.close()


if __name__ == "__main__":
    unittest.main()
