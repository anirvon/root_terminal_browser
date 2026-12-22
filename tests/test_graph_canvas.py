import importlib.util
from pathlib import Path
import tempfile
import unittest
from unittest.mock import Mock

import numpy as np
from PIL import Image

from src import export_png, root_canvas


def data_coordinates(image, axes):
    # Exclude the axes and use ROOT's default margins to convert pixels to linear data coordinates.
    left, top = image.width // 5, image.height // 5
    pixels = np.asarray(image.convert("L"))[top:-top, left:-left]
    row, column = np.nonzero(pixels < 150)
    x = ((column + left) / image.width - 0.1) / 0.8
    y = (0.9 - (row + top) / image.height) / 0.8
    return [axis["low"] + position * (axis["high"] - axis["low"]) for axis, position in zip(axes, (x, y))]


class GraphCanvasTest(unittest.TestCase):
    def test_log_view_selects_the_same_rows_for_points_and_errors(self):
        graph = dict(x=[-1, 1, 2, 3], y=[10, 20, 30, 0], ex_low=[0, 1, 2, 0], ex_high=[0, 3, 4, 0], ey_low=[0, 5, 6, 0], ey_high=[0, 7, 8, 0])
        axes = [dict(log=True)] * 2
        cases = [("TGraph", []), ("TGraphErrors", [[1, 2], [5, 6]]), ("TProfile", [[1, 2], [5, 6]]),
                 ("TGraphAsymmErrors", [[1, 2], [3, 4], [5, 6], [7, 8]])]
        for kind, errors in cases:
            with self.subTest(kind=kind):
                root = Mock()
                root_canvas.draw_graph(root, dict(graph, classname=kind), axes)
                factory = root.TGraphErrors if kind == "TProfile" else getattr(root, kind)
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
        request = dict(name="scan;1", graph=graph, axes=axes, stats_box=None, canvas_size=(1350, 825),
                       description="TGraphAsymmErrors   1 point   Non-finite 0")
        with tempfile.TemporaryDirectory() as folder:
            png = export_png.render_png(dict(request, workspace=folder), Path(root_canvas.__file__).read_text())
        with Image.open(png) as image:
            self.assertEqual(image.info["Title"], graph["title"])
            self.assertEqual(image.info["Description"], request["description"])
            x, y = data_coordinates(image, axes)
            np.testing.assert_allclose([x.min(), x.max(), y.min(), y.max()], [3., 8., 2., 7.], atol=0.05)

    @unittest.skipUnless(importlib.util.find_spec("ROOT"), "The native canvas needs PyROOT.")
    def test_profile_png_keeps_zero_means_and_errors_and_omits_empty_bins(self):
        style = dict(divisions=510, plain_log=False, more_log=False)
        graph = dict(classname="TProfile", title="Mean signal", x_label="Time [ns]", y_label="Mean signal [mV]", styles=[style, style],
                     profile=dict(edges=[0, 4, 6, 10], entries=8), x=[2., 8.], y=[0., 2.], ex_low=[0., 0.], ex_high=[0., 0.],
                     ey_low=[1., 0.], ey_high=[1., 0.], skipped=0)
        axes = [dict(low=0, high=10, log=False), dict(low=-5, high=5, log=False)]
        request = dict(name="profile;1", graph=graph, axes=axes, stats_box=None, canvas_size=(1350, 825))
        with tempfile.TemporaryDirectory() as folder:
            image = export_png.canvas_image(dict(request, workspace=folder), Path(root_canvas.__file__).read_text())
        x, y = data_coordinates(image, axes)
        self.assertTrue(np.all((np.abs(x - 2) < 0.1) | (np.abs(x - 8) < 0.1)))
        np.testing.assert_allclose([y[x < 4].min(), y[x < 4].max(), y[x > 6].mean()], [-1., 1., 2.], atol=0.05)
