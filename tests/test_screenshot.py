"""Check the text and plot colors in a browser screenshot."""

import os
import unittest
from unittest.mock import patch

from src.export_png import terminal_image


class ScreenshotTest(unittest.TestCase):
    # The first cell has reverse video. The other two have explicit text and background colors.
    frame = dict(columns=3, rows=1, crop=[0, 0, 3, 1], ansi="\x1b[7m \x1b[0;38;2;82;135;153m#\x1b[48;2;0;34;78m ")

    def test_screenshot_foreground_keeps_plot_colors(self):
        with patch.dict(os.environ, ROOT_BROWSER_SCREENSHOT_FG="#21FF21"):
            shot, text = terminal_image(self.frame, screenshot=True)
            plot, _ = terminal_image(self.frame)
        self.assertEqual(text, " #")
        self.assertEqual(shot.getpixel((0, 0)), (33, 255, 33))
        self.assertEqual(plot.getpixel((0, 0)), (229, 229, 229))
        explicit = (shot.width // 3, 0, shot.width, shot.height)
        self.assertEqual(shot.crop(explicit).tobytes(), plot.crop(explicit).tobytes())

    def test_invalid_screenshot_foreground(self):
        with patch.dict(os.environ, ROOT_BROWSER_SCREENSHOT_FG="invalid"):
            with self.assertRaisesRegex(ValueError, "ROOT_BROWSER_SCREENSHOT_FG"):
                terminal_image(self.frame, screenshot=True)
