"""Read each object in the sample file with the production ROOT reader."""

import json
from pathlib import Path
import subprocess
import sys
from threading import Event
import unittest

import awkward as ak
import numpy as np
import uproot

from input_integrity import unchanged_input
from test_reader import load_reader


class DemoTest(unittest.TestCase):
    def test_vector_of_hit_energies(self):
        sample = Path(__file__).resolve().parents[1] / "examples/browser-demo.root"
        reader = load_reader()
        with unchanged_input(sample), uproot.open(sample, array_cache=None) as root:
            tree = root["trees/Events"]
            branch = tree["hit_energy_GeV"]
            self.assertEqual(branch.typename, "std::vector<double>")
            energies = branch.array()
            np.testing.assert_array_equal(ak.num(energies), tree["n_hits"].array())
            np.testing.assert_allclose(ak.sum(energies, axis=1), tree["energy_GeV"].array())
            values = ak.to_numpy(ak.flatten(energies))
            histogram = reader.branch_histogram(branch, Event())
            self.assertEqual(histogram, reader.branch_histogram(branch, Event(), cache_bytes=0))
            self.assertEqual((histogram["entries"], histogram["finite"], histogram["skipped"]), (tree.num_entries, len(values), 0))
            np.testing.assert_array_equal(histogram["values"], np.histogram(values, bins=histogram["edges"])[0])
            self.assertAlmostEqual(histogram["stats"]["mean"], values.mean())
            self.assertAlmostEqual(histogram["stats"]["std_dev"], values.std())

    def test_browser_demo(self):
        project = Path(__file__).resolve().parents[1]
        sample = project / "examples/browser-demo.root"
        reader = load_reader()
        supported = reader.HISTOGRAM_CLASSES | reader.GRAPH_CLASSES | {"TTree", "TNtuple", "TNtupleD", "TMultiGraph", "TCanvas", "TPad"}
        seen, unsupported = set(), set()
        plots = {}
        pads = ["spectrum", "correlation", "waveform", "voltage", "calibration", "comparison"]
        with unchanged_input(sample), subprocess.Popen([sys.executable, project / "src/root_reader.py", sample],
                                                      stdin=subprocess.PIPE, stdout=subprocess.PIPE) as proc:
            try:
                top = json.loads(proc.stdout.readline())["nodes"]
                self.assertEqual(top[0]["classname"], "TGraphAsymmErrors")
                pending = [([], [], top)]
                while pending:
                    parent, names, nodes = pending.pop()
                    self.assertTrue(nodes, parent)
                    for node in nodes:
                        keys = parent + [node["key"]]
                        path = names + [node["name"]]
                        kind, classname = node["kind"], node["classname"]
                        if kind == "other":
                            unsupported.add(classname)
                            continue
                        op = "list" if kind == "container" else "plot"
                        proc.stdin.write(json.dumps(dict(op=op, path=keys)).encode() + b"\n")
                        proc.stdin.flush()
                        reply = json.loads(proc.stdout.readline())
                        if kind == "branch" and node["name"] == "trigger":
                            self.assertTrue(reply.get("unsupported"), reply)
                            continue
                        self.assertNotIn("error", reply, (path, reply.get("error")))
                        seen.add(classname)
                        if kind == "container":
                            pending.append((keys, path, reply["nodes"]))
                            if path == ["detector;1"]:
                                self.assertEqual([child["name"] for child in reply["nodes"]], pads)
                            elif path == ["energy_overlay;1"]:
                                self.assertEqual([child["name"] for child in reply["nodes"]], ["pions", "protons", "legend"])
                        elif kind == "graph":
                            graph = reply["graph"]
                            self.assertGreater(len(graph["x"]), 1)
                            self.assertEqual(graph["skipped"], 0)
                            if classname == "TGraphAsymmErrors":
                                self.assertNotEqual(graph["ex_low"], graph["ex_high"])
                                self.assertNotEqual(graph["ey_low"], graph["ey_high"])
                        else:
                            key = "heatmap" if classname in reader.HISTOGRAM_2D else "histogram"
                            self.assertTrue(any(reply[key]["values"]), path)
                        if kind in ("histogram", "graph"):
                            plots[tuple(path)] = reply
            finally:
                proc.stdin.close()
        self.assertEqual(proc.returncode, 0)
        self.assertFalse(supported - seen, supported - seen)
        self.assertEqual(unsupported, {"TLine", "TLegend", "TObjString"})
        # Compare the complete plots, including their titles, statistics and error arrays.
        originals = [("spectra;1", "energy;1"), ("maps;1", "energy;1"), ("graphs;1", "pulse;1"), ("graphs;1", "gain;1"), ("response;1",)]
        for pad, path in zip(pads, originals):
            self.assertEqual(plots["detector;1", pad, path[-1].rsplit(";", 1)[0]], plots[path], path)
        self.assertEqual(plots["detector;1", "calibration", "profile"], plots["profile;1",])
        self.assertEqual(plots["profile;1",]["graph"]["profile"]["entries"], 2048)
        for name in ("A", "B"):
            self.assertEqual(plots["detector;1", "comparison", "channels", name], plots["graphs;1", "channels;1", name])

        pions, protons = (plots["energy_overlay;1", name]["histogram"] for name in ("pions", "protons"))
        self.assertEqual(pions["edges"], protons["edges"])
        np.testing.assert_allclose(pions["edges"], np.linspace(0., 5., 51))
        self.assertLess(np.argmax(protons["values"]), np.argmax(pions["values"]))
        self.assertEqual(max(pions["values"]), 3 * max(protons["values"]))
        separation = pions["stats"]["mean"] - protons["stats"]["mean"]
        for hist in (pions, protons):
            self.assertEqual(sum(hist["values"]), hist["entries"])
            peak = np.argmax(hist["values"])
            low, high = hist["edges"][peak:peak + 2]
            self.assertAlmostEqual(hist["stats"]["mean"], (low + high) / 2, delta=(high - low) / 2)
            # Rounding bin counts to integers can change the standard deviation slightly.
            self.assertGreaterEqual(separation / hist["stats"]["std_dev"], 0.98)
            self.assertLessEqual(separation / hist["stats"]["std_dev"], 2.02)
