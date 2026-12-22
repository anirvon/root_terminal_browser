import importlib.util
from pathlib import Path
import tempfile
import unittest
from unittest.mock import Mock

import numpy as np

from src import export_png, root_canvas


class HistogramCanvasTest(unittest.TestCase):
    def test_box_avoids_signed_peaks_and_narrow_log_bins(self):
        canvas = Mock()
        for margin in ("Left", "Right", "Bottom", "Top"):
            getattr(canvas, f"Get{margin}Margin").return_value = 0.1
        linear = [dict(low=0, high=10, log=False), dict(low=-100, high=100, log=False)]
        log = [dict(low=1, high=1000, log=True), dict(low=0.1, high=100, log=True)]
        for axes, edges, values in [(linear, [0, 1, 9, 10], [-100, 0, 100]), (log, [1, 2, 900, 900.01, 1000], [-1, 0, 100, 0])]:
            with self.subTest(axes=axes):
                origin = root_canvas.stats_origin(canvas, edges, None, axes, np.array(values), 0.225, 0.114)
                np.testing.assert_allclose(origin, (0.11, 0.786))

    @unittest.skipUnless(importlib.util.find_spec("ROOT"), "The native canvas needs PyROOT.")
    def test_png_keeps_the_top_of_a_right_hand_peak_visible(self):
        style = dict(divisions=510, plain_log=False, more_log=False)
        hist = dict(title="Energy spectrum", x_label="Energy [GeV]", y_label="Events per bin", styles=[style, style],
                    edges=list(range(11)), values=[0] * 8 + [100, 0], sumw2=[], underflow=0, overflow=0, entries=100, finite=None)
        axes = [dict(low=0, high=10, log=False), dict(low=0, high=100, log=False)]
        stats = dict(fields=[["Entries", "100"], ["Mean", "8.5"], ["Std Dev", "0"]])
        request = dict(name="energy;1", histogram=hist, axes=axes, stats_box=stats, canvas_size=(1350, 825))
        with tempfile.TemporaryDirectory() as folder:
            image = export_png.canvas_image(dict(request, workspace=folder), Path(root_canvas.__file__).read_text())
        pixels = np.asarray(image.convert("L"))
        # The peak spans 8% of the canvas width. ROOT adds a 5% margin above it.
        w, h = image.size
        peak = pixels[int(h * 0.12):int(h * 0.16), int(w * 0.74):int(w * 0.82)]
        self.assertGreater((peak < 150).sum(axis=1).max(), w * 0.07)
        self.assertTrue((pixels[int(h * 0.12):int(h * 0.21), int(w * 0.12):int(w * 0.33)] < 150).any())
