"""Test saved canvases, independent pads and objects with the same name."""

import importlib.util
from pathlib import Path
import tempfile
import unittest

import numpy as np
import uproot

from input_integrity import unchanged_input
from test_reader import load_reader


class CanvasReaderTest(unittest.TestCase):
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
