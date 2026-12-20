"""Compare saved profiles with ROOT, including empty bins and weighted errors."""

import importlib.util
import json
from pathlib import Path
import tempfile
import unittest

import numpy as np
from uproot.writing.identify import to_TAxis, to_TProfile

from test_graph_reader import run_reader
from test_reader import load_reader


class ProfileReaderTest(unittest.TestCase):
    def test_rebuild_statistics_from_bin_sums(self):
        reader = load_reader()
        self.assertEqual(reader.object_kind("TProfile2D"), "other")
        # The first bin contains -2 and +2. The second bin is empty. The third contains 5.
        sums = np.array([0., 0., 0., 5., 0.])
        squares = np.array([0., 8., 0., 25., 0.])
        weights = np.array([0., 2., 0., 1., 0.])
        profile = to_TProfile("p", "", sums, 3., 0., 0., 0., 0., 0., 0., squares, weights, np.empty(0), to_TAxis("xaxis", "", 3, 0., 3.))
        graph = reader.stored_profile(profile)
        np.testing.assert_allclose(graph["x"], [0.5, 2.5])
        np.testing.assert_allclose(graph["y"], [0., 5.])
        np.testing.assert_allclose(graph["ey_low"], [np.sqrt(2.), 0.])
        for stats, values in zip(graph["stats"], ([0.5, 0.5, 2.5], [-2., 2., 5.])):
            self.assertAlmostEqual(stats["mean"], np.mean(values))
            self.assertAlmostEqual(stats["std_dev"], np.std(values))

    def test_invalid_profile_arrays(self):
        reader = load_reader()
        x = to_TAxis("xaxis", "", 1, 0., 1.)
        weights = np.array([0., 1., 0.])
        for squares, reason in [(np.empty(0), "bin count"), (np.array([0., np.inf, 0.]), "non-finite")]:
            profile = to_TProfile("p", "", weights, 1., 1., 1., 0., 0., 1., 1., squares, weights, np.empty(0), x)
            with self.assertRaisesRegex(ValueError, reason):
                reader.stored_profile(profile)

    @unittest.skipUnless(importlib.util.find_spec("ROOT"), "PyROOT is required to write profiles and canvases.")
    def test_weighted_modes_canvas_and_wire_formats(self):
        import ROOT

        ROOT.gROOT.SetBatch(True)
        reader = load_reader()
        edges = np.array([-3., -1., 0., 3., 4., 10.])
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / "profiles.root"
            with ROOT.TFile(str(path), "RECREATE"):
                profile = ROOT.TProfile("response", "Response;Energy [GeV];Signal [mV]", 5, edges)
                profile.SetDirectory(0)
                profile.GetXaxis().SetNdivisions(-505)
                profile.GetYaxis().SetMoreLogLabels(True)
                profile.Write("empty")
                # Include flow bins, a mean of zero, an empty bin, a single entry and a bin with cancelling weights.
                for x, y, w in [(-5., 1., 1.), (-2.5, 2., 2.), (-2.5, -4., 1.), (1., 7., 1.), (3.5, 1., 1.), (3.5, 3., -1.),
                                (5., 6., 3.), (6., 2., 2.), (11., 1., 5.)]:
                    profile.Fill(x, y, w)
                modes = {"mean": "", "spread": "s", "integer": "i", "gaussian": "g"}
                for name, mode in modes.items():
                    profile.SetErrorOption(mode)
                    profile.Write(name)
                profile.GetXaxis().SetRange(1, 3)
                canvas = ROOT.TCanvas("overview", "", 600, 400)
                canvas.Divide(1, 1)
                canvas.cd(1)
                profile.Draw()
                canvas.Write()
                canvas.Close()

            requests = [dict(op="plot", path=["empty;1"], format="f64le-v2")]
            for name in modes:
                requests.extend([dict(op="plot", path=[name + ";1"]), dict(op="plot", path=[name + ";1"], format="f64le-v2")])
            requests.extend([dict(op="list", path=["overview;1", 0]), dict(op="plot", path=["overview;1", 0, 0])])
            stream = run_reader(path, requests)
            nodes = json.loads(stream.readline())["nodes"]
            self.assertEqual([node["kind"] for node in nodes], ["graph"] * 5 + ["container"])
            empty = json.loads(stream.readline())
            self.assertEqual(empty["binary_lengths"], [0] * 6)
            self.assertEqual(empty["graph"]["profile"], dict(edges=edges.tolist(), entries=0))
            profile.GetXaxis().SetRange(0, 0)
            for name, mode in modes.items():
                with self.subTest(name=name):
                    profile.SetErrorOption(mode)
                    graph = json.loads(stream.readline())["graph"]
                    self.assertEqual(graph["classname"], "TProfile")
                    self.assertEqual(graph["profile"], dict(edges=edges.tolist(), entries=profile.GetEntries()))
                    self.assertEqual((graph["title"], graph["x_label"], graph["y_label"]), ("Response", "Energy [GeV]", "Signal [mV]"))
                    self.assertEqual(graph["styles"][0]["divisions"], -505)
                    self.assertTrue(graph["styles"][1]["more_log"])
                    self.check_stats(profile, graph)
                    bins = [1, 3, 5]
                    np.testing.assert_allclose(graph["x"], [profile.GetBinCenter(i) for i in bins])
                    np.testing.assert_allclose(graph["y"], [profile.GetBinContent(i) for i in bins])
                    for side in ("low", "high"):
                        self.assertEqual(graph["ex_" + side], [0.] * 3)
                        np.testing.assert_allclose(graph["ey_" + side], [profile.GetBinError(i) for i in bins])
                    header = json.loads(stream.readline())
                    self.assertEqual(header["binary_lengths"], [3] * 6)
                    for key in reader.GRAPH_ARRAYS:
                        self.assertEqual(stream.read(24), np.asarray(graph.pop(key), dtype="<f8").tobytes())
                    self.assertEqual(header["graph"], graph)
            self.assertEqual(json.loads(stream.readline())["nodes"][0]["kind"], "graph")
            from_pad = json.loads(stream.readline())["graph"]
            profile.GetXaxis().SetRange(1, 3)
            self.check_stats(profile, from_pad)
            self.assertEqual(from_pad["y"], [profile.GetBinContent(i) for i in (1, 3, 5)])
            self.assertEqual(stream.read(), b"")

    def check_stats(self, profile, graph):
        for axis, stats in enumerate(graph["stats"], 1):
            self.assertAlmostEqual(stats["mean"], profile.GetMean(axis))
            self.assertAlmostEqual(stats["std_dev"], profile.GetStdDev(axis))
