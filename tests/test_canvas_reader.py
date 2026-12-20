"""Test saved canvases, independent pads and objects with the same name."""

import importlib.util
from contextlib import redirect_stdout
import io
import json
from pathlib import Path
import tempfile
import unittest

import numpy as np
import uproot

from input_integrity import unchanged_input
from test_reader import load_reader


class CanvasReaderTest(unittest.TestCase):
    def test_canvas_request_keeps_listing_and_draw_order(self):
        sample = Path(__file__).resolve().parents[1] / "examples/browser-demo.root"
        reader = load_reader()
        with unchanged_input(sample), uproot.open(sample, object_cache=None, custom_classes=dict(uproot.classes)) as root:
            cache = reader.ContainerCache(root)
            output = io.StringIO()
            with redirect_stdout(output):
                for op in ("canvas", "list"):
                    reader.handle_request(cache, dict(op=op, path=["detector;1"]), None, None)
            reply, listing = map(json.loads, output.getvalue().splitlines())
            preview = reply.pop("canvas")
            self.assertEqual(reply, listing)
            pads = preview["pads"]
            self.assertEqual([p["name"] for p in pads], ["spectrum", "correlation", "waveform", "voltage", "calibration", "comparison"])
            self.assertEqual(preview["omitted"], [])
            for i, pad in enumerate(pads):
                left, bottom = (i % 3) / 3 + 0.01, 0.51 if i < 3 else 0.01
                np.testing.assert_allclose(pad["bounds"], [left, bottom, left + 1 / 3 - 0.02, bottom + 0.48])
                self.assertEqual(pad["omitted"], [])
                self.assertEqual(pad["log"], [False, False, False])
            self.assertEqual(len(pads[0]["layers"][0]["histogram"]["values"]), 40)
            self.assertEqual(len(pads[1]["layers"][0]["heatmap"]["values"]), 40 * 40)
            self.assertEqual(pads[1]["layers"][1]["line"], [1., 1., 9., 9.])
            self.assertEqual([layer["graph"]["classname"] for layer in pads[4]["layers"]], ["TGraphAsymmErrors", "TProfile"])
            self.assertEqual([layer["name"] for layer in pads[5]["layers"]], ["Channel A", "Channel B"])
            canvas = cache.container
            limited = reader.canvas_preview(canvas, listing["nodes"], cells=42)
            self.assertIn("TH2D", limited["omitted"])
            self.assertEqual(limited["pads"][0], pads[0])
            self.assertEqual([layer["name"] for layer in limited["pads"][1]["layers"]], ["TLine"])
            self.assertEqual(cache.resolve(["detector;1", 1, 0], listing=False).classname, "TH2D")

    def test_reuse_canvas_across_pads(self):
        sample = Path(__file__).resolve().parents[1] / "examples/browser-demo.root"
        reader = load_reader()
        reader.uproot = uproot
        with unchanged_input(sample), uproot.open(sample, object_cache=None, custom_classes=dict(uproot.classes)) as root:
            cache = reader.ContainerCache(root)
            classes = root.file.custom_classes
            previous = {name: classes.get(name) for name in ("TCanvas", "TVirtualPad", "TGraphMultiErrors", "TGraphPolar")}
            canvas = cache.resolve(["detector;1"], listing=True)
            self.assertEqual(previous, {name: classes.get(name) for name in previous})
            self.assertEqual(cache.resolve(["detector;1", 0, 0], listing=False).classname, "TH1D")
            comparison = cache.resolve(["detector;1", 5], listing=True)
            self.assertEqual([node["classname"] for node in reader.drawing_nodes(comparison)], ["TMultiGraph", "TLegend"])
            self.assertEqual(cache.resolve(["detector;1", 5, 0, 1], listing=False).member("fName"), "B")
            self.assertIs(cache.container, canvas)
            cache.resolve(["graphs;1"], listing=True)
            self.assertIsNot(cache.container, canvas)

    @unittest.skipUnless(importlib.util.find_spec("ROOT"), "PyROOT is required to write canvases.")
    def test_cycles_nested_pads_and_duplicate_names(self):
        import ROOT

        ROOT.gROOT.SetBatch(True)
        reader = load_reader()
        reader.uproot = uproot
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "nested.root"
            with ROOT.TFile(str(path), "RECREATE") as root:
                root.mkdir("plots").cd()
                canvas = ROOT.TCanvas("overview", "Overview", 600, 400)
                canvas.Write()
                canvas.SetLogy()
                base = ROOT.TGraph(2, np.array([1., 2.]), np.array([1., 10.]))
                base.SetName("base")
                base.Draw("AP")
                overlay = ROOT.TGraph(2, np.array([1., 2.]), np.array([3., 8.]))
                overlay.SetName("overlay")
                overlay.Draw("P")
                ndc = ROOT.TLine(0., 0., 1., 1.)
                ndc.SetNDC()
                ndc.Draw()
                canvas.Write("direct")
                canvas.Clear()
                canvas.SetLogy(False)
                canvas.Divide(2, 1)
                pad = canvas.cd(1)
                pad.Divide(1, 1)
                pad.cd(1)
                line = ROOT.TLine(0., 0., 1., 1.)
                line.Draw()
                first = ROOT.TGraph(2, np.array([1., 2.]), np.array([3., 4.]))
                second = ROOT.TGraph(2, np.array([1., 2.]), np.array([7., 8.]))
                first.Draw("P")
                second.Draw("P")
                canvas.Write()
                pad.Write("individual")
                canvas.Close()

            with unchanged_input(path), uproot.open(path, object_cache=None, custom_classes=dict(uproot.classes)) as root:
                cache = reader.ContainerCache(root)
                direct = cache.resolve(["plots;1", "direct;1"], listing=True)
                single, = reader.canvas_preview(direct, reader.drawing_nodes(direct))["pads"]
                self.assertEqual(single["bounds"], [0., 0., 1., 1.])
                self.assertEqual(single["log"], [False, True, False])
                self.assertEqual([layer["name"] for layer in single["layers"]], ["base", "overlay"])
                self.assertEqual(single["omitted"], ["TLine"])
                canvas = cache.resolve(["plots;1", "overview;2"], listing=True)
                nested, empty = reader.canvas_preview(canvas, reader.drawing_nodes(canvas))["pads"]
                np.testing.assert_allclose(nested["bounds"], [0.0148, 0.0198, 0.4852, 0.9802])
                self.assertEqual([layer["name"] for layer in nested["layers"]], ["TLine", "Graph 2", "Graph 3"])
                self.assertEqual(empty["layers"], [])
                for key in (["overview;2", 0, 0], ["individual;1", 0]):
                    parent = ["plots;1"] + key
                    listing = reader.list_objects(cache.resolve(parent, listing=True))
                    self.assertEqual([node["name"] for node in listing["nodes"]], ["TLine", "Graph 2", "Graph 3"])
                    self.assertEqual([node["kind"] for node in listing["nodes"]], ["other", "graph", "graph"])
                    for index, expected in enumerate(([3., 4.], [7., 8.]), 1):
                        graph = cache.resolve(parent + [index], listing=False)
                        np.testing.assert_array_equal(reader.stored_graph(graph)["y"], expected)
                for key in (["overview;1"], ["overview;2", 1]):
                    empty = cache.resolve(["plots;1"] + key, listing=True)
                    self.assertEqual(reader.list_objects(empty), dict(nodes=[], detail="0 objects"))
