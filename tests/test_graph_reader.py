import importlib.util
import io
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

import numpy as np
import uproot

from input_integrity import unchanged_input
from test_reader import load_reader


def run_reader(path, requests):
    script = Path(__file__).resolve().parents[1] / "src/root_reader.py"
    lines = "".join(json.dumps(request) + "\n" for request in requests)
    with unchanged_input(path):
        result = subprocess.run([sys.executable, script, path], input=lines.encode(), stdout=subprocess.PIPE, check=True, timeout=30)
    return io.BytesIO(result.stdout)


class GraphReaderTest(unittest.TestCase):
    @unittest.skipUnless(hasattr(uproot, "as_TGraph"), "This uproot version cannot create graphs.")
    def test_graph_points_and_titles(self):
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "graphs.root"
            with uproot.recreate(path) as root:
                data = dict(x=[3., np.inf, 1., 3., 0.], y=[-5., 2., 0., 5., np.nan])
                root["d/g"] = uproot.as_TGraph(data, title="Signal", xAxisLabel="Time [ns]", yAxisLabel="Voltage [V]", minY=-6., maxY=6.)
                root["d/g"] = uproot.as_TGraph(dict(x=[0.], y=[np.inf]), minY=-1., maxY=1.)
                root["d/single"] = uproot.as_TGraph(dict(x=[2.], y=[-3.]))
            requests = [dict(op="plot", path=["d;1", key]) for key in ("g;2", "g;1", "single;1")]
            stream = run_reader(path, requests)
            self.assertEqual(json.loads(stream.readline())["nodes"][0]["kind"], "container")
            self.assertIn("No finite points", json.loads(stream.readline())["error"])
            graph = json.loads(stream.readline())["graph"]
            self.assertEqual((graph["title"], graph["x_label"], graph["y_label"]), ("Signal", "Time [ns]", "Voltage [V]"))
            self.assertEqual((graph["x"], graph["y"], graph["skipped"]), ([3., 1., 3.], [-5., 0., 5.], 2))
            for axis, stats in zip("xy", graph["stats"]):
                self.assertAlmostEqual(stats["mean"], np.mean(graph[axis]))
                self.assertAlmostEqual(stats["std_dev"], np.std(graph[axis]))
            single = json.loads(stream.readline())["graph"]
            self.assertEqual(single["stats"], [dict(mean=2., std_dev=0.), dict(mean=-3., std_dev=0.)])

    @unittest.skipUnless(hasattr(uproot, "as_TGraph"), "This uproot version cannot create graphs.")
    def test_asymmetric_errors_follow_the_coordinate_mask(self):
        reader = load_reader()
        data = dict(x=[4., np.nan, 1., 1.], y=[3., 5., -2., np.inf], x_errors_low=[0., 9., 1., 9.], x_errors_high=[2., 9., 3., 9.],
                    y_errors_low=[4., np.nan, 5., 9.], y_errors_high=[6., 9., 7., 9.])
        graph = reader.stored_graph(uproot.as_TGraph(data))
        for key, expected in zip(("x", "y", "ex_low", "ex_high", "ey_low", "ey_high"), ([4, 1], [3, -2], [0, 1], [2, 3], [4, 5], [6, 7])):
            np.testing.assert_array_equal(graph[key], expected)
        for invalid in (np.inf, np.nan, -1.):
            data["y_errors_low"][0] = invalid
            with self.assertRaisesRegex(ValueError, "invalid error bar"):
                reader.stored_graph(uproot.as_TGraph(data))

    def test_branch_errors_distinguish_unsupported_types(self):
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "branches.root"
            with uproot.recreate(path) as root:
                tree = root.mktree("events", {"label": "string", "x": "float64"})
                tree.extend({"label": ["abc"], "x": np.array([np.nan])})
            stream = run_reader(path, [dict(op="plot", path=["events;1", index]) for index in (0, 1)])
            stream.readline()
            unsupported = json.loads(stream.readline())
            self.assertIn("numeric branch", unsupported["error"])
            self.assertTrue(unsupported["unsupported"])
            empty = json.loads(stream.readline())
            self.assertIn("No finite", empty["error"])
            self.assertNotIn("unsupported", empty)

    @unittest.skipUnless(importlib.util.find_spec("ROOT"), "PyROOT is required to write graphs with errors.")
    def test_mixed_multigraph_and_binary_arrays(self):
        import ROOT

        x, y = np.array([3., 1., 3., 2.]), np.array([-5., 4., 2., 0.])
        xl, xh, yl, yh = [np.arange(4, dtype=float) + offset for offset in (0., 0.5, 1., 2.)]
        plain = ROOT.TGraph(4, x, y)
        symmetric = ROOT.TGraphErrors(4, x, y, xl, yl)
        asymmetric = ROOT.TGraphAsymmErrors(4, x, y, xl, xh, yl, yh)
        asymmetric.SetTitle("Calibration;Time [s];Energy [GeV]")
        asymmetric.GetXaxis().SetNdivisions(-504)
        graphs = [plain, ROOT.TGraphPolar(4, x, y, xl, yl), symmetric, asymmetric]
        group = ROOT.TMultiGraph()
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "graphs.root"
            with ROOT.TFile(str(path), "RECREATE"):
                for obj in graphs:
                    obj.SetName("Graph")
                    obj.Write(obj.ClassName())
                    group.Add(obj)
                    ROOT.SetOwnership(obj, False)
                group.Write("group")
                ROOT.TGraph().Write("empty")
                surface = ROOT.TGraph2D(4, x, y, xl)
                surface.SetDirectory(0)
                surface.Write("surface")
            expected = {0: (x, y, [], [], [], []), 2: (x, y, xl, xl, yl, yl), 3: (x, y, xl, xh, yl, yh)}
            requests = [dict(op="list", path=["group;1"]), dict(op="plot", path=["empty;1"])]
            for index in expected:
                requests.append(dict(op="plot", path=["group;1", index]))
                requests.append(dict(op="plot", path=[graphs[index].ClassName() + ";1"], format="f64le-v2"))
            stream = run_reader(path, requests)
            kinds = {node["name"]: node["kind"] for node in json.loads(stream.readline())["nodes"]}
            self.assertEqual((kinds["group;1"], kinds["surface;1"], kinds["TGraphPolar;1"]), ("container", "other", "other"))
            children = json.loads(stream.readline())["nodes"]
            self.assertEqual([node["key"] for node in children], list(range(4)))
            self.assertEqual([node["kind"] for node in children], ["graph", "other", "graph", "graph"])
            self.assertEqual([node["name"] for node in children], ["Graph 1", "Graph 2", "Graph 3", "Graph 4"])
            self.assertIn("no points", json.loads(stream.readline())["error"])
            for index, arrays in expected.items():
                name = graphs[index].ClassName()
                with self.subTest(name=name):
                    self.assertEqual(kinds[name + ";1"], "graph")
                    graph = json.loads(stream.readline())["graph"]
                    self.assertEqual(graph["classname"], name)
                    if name == "TGraphAsymmErrors":
                        self.assertEqual((graph["title"], graph["x_label"], graph["y_label"]), ("Calibration", "Time [s]", "Energy [GeV]"))
                        self.assertEqual(graph["styles"][0]["divisions"], -504)
                    for key, values in zip(("x", "y", "ex_low", "ex_high", "ey_low", "ey_high"), arrays):
                        np.testing.assert_array_equal(graph.pop(key, []), values)
                    header = json.loads(stream.readline())
                    self.assertEqual(header["graph"], graph)
                    self.assertEqual(header["binary_lengths"], list(map(len, arrays)))
                    for values in arrays:
                        self.assertEqual(stream.read(8 * len(values)), np.asarray(values, dtype="<f8").tobytes())
            self.assertEqual(stream.read(), b"")
