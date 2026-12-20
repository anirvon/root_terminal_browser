import importlib.util
from pathlib import Path
import tempfile
import unittest
from unittest.mock import Mock

import numpy as np
from PIL import Image

from src import export_png, root_canvas


class GraphCanvasTest(unittest.TestCase):
    def test_log_view_selects_the_same_rows_for_points_and_errors(self):
        graph = dict(x=[-1, 1, 2, 3], y=[10, 20, 30, 0], ex_low=[0, 1, 2, 0], ex_high=[0, 3, 4, 0], ey_low=[0, 5, 6, 0], ey_high=[0, 7, 8, 0])
        axes = [dict(log=True)] * 2
        for kind, errors in [("TGraph", []), ("TGraphErrors", [[1, 2], [5, 6]]), ("TGraphAsymmErrors", [[1, 2], [3, 4], [5, 6], [7, 8]])]:
            with self.subTest(kind=kind):
                root = Mock()
                root_canvas.draw_graph(root, dict(graph, classname=kind), axes)
                factory = getattr(root, kind)
                count, *arrays = factory.call_args.args
                self.assertEqual(count, 2)
                np.testing.assert_array_equal(arrays, [[1, 2], [20, 30]] + errors)
                factory.return_value.Draw.assert_called_once_with("P")

    @unittest.skipUnless(importlib.util.find_spec("ROOT"), "The native canvas needs PyROOT.")
    def test_png_preserves_four_different_error_lengths(self):
        style = dict(divisions=510, plain_log=False, more_log=False)
        graph = dict(classname="TGraphAsymmErrors", title="Detector scan", x_label="Time [ns]", y_label="Signal [mV]", styles=[style, style],
                     x=[4.], y=[5.], ex_low=[1.], ex_high=[4.], ey_low=[3.], ey_high=[2.], skipped=0)
        axes = [dict(low=0, high=10, log=False)] * 2
        with tempfile.TemporaryDirectory() as directory:
            request = dict(name="scan;1", directory=directory, graph=graph, axes=axes, stats_box=None)
            path = export_png.save_png(request, Path(root_canvas.__file__).read_text())
            with Image.open(path) as image:
                self.assertEqual(image.info["Title"], graph["title"])
                self.assertIn("1 point", image.info["Description"])
                # Omit the axes. The default ROOT margins take 10% on each side.
                left, top = image.width // 5, image.height // 5
                pixels = np.asarray(image.convert("L"))[top:-top, left:-left]
                row, column = np.nonzero(pixels < 150)
                x = ((column + left) / image.width - 0.1) / 0.08
                y = (0.9 - (row + top) / image.height) / 0.08
                np.testing.assert_allclose([x.min(), x.max(), y.min(), y.max()], [3., 8., 2., 7.], atol=0.05)
