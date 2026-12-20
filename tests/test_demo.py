"""Read each object in the sample file with the production ROOT reader."""

import json
from pathlib import Path
import subprocess
import sys
import unittest

from input_integrity import unchanged_input
from test_reader import load_reader


class DemoTest(unittest.TestCase):
    def test_browser_demo(self):
        project = Path(__file__).resolve().parents[1]
        sample = project / "examples/browser-demo.root"
        reader = load_reader()
        supported = reader.HISTOGRAM_CLASSES | reader.GRAPH_CLASSES | {"TTree", "TNtuple", "TNtupleD", "TMultiGraph"}
        seen, unsupported = set(), set()
        with unchanged_input(sample), subprocess.Popen([sys.executable, project / "src/root_reader.py", sample],
                                                      stdin=subprocess.PIPE, stdout=subprocess.PIPE) as proc:
            try:
                top = json.loads(proc.stdout.readline())["nodes"]
                self.assertEqual(top[0]["classname"], "TGraphAsymmErrors")
                pending = [([], top)]
                while pending:
                    parent, nodes = pending.pop()
                    self.assertTrue(nodes, parent)
                    for node in nodes:
                        path = parent + [node["key"]]
                        kind, classname = node["kind"], node["classname"]
                        if kind == "other":
                            unsupported.add(classname)
                            continue
                        op = "list" if kind == "container" else "plot"
                        proc.stdin.write(json.dumps(dict(op=op, path=path)).encode() + b"\n")
                        proc.stdin.flush()
                        reply = json.loads(proc.stdout.readline())
                        if kind == "branch" and node["name"] == "trigger":
                            self.assertTrue(reply.get("unsupported"), reply)
                            continue
                        self.assertNotIn("error", reply, (path, reply.get("error")))
                        seen.add(classname)
                        if kind == "container":
                            pending.append((path, reply["nodes"]))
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
            finally:
                proc.stdin.close()
        self.assertEqual(proc.returncode, 0)
        self.assertFalse(supported - seen, supported - seen)
        self.assertTrue({"TCanvas", "TProfile", "TObjString"} <= unsupported, unsupported)
