"""Check the text and plot colors in a browser screenshot."""

import unittest

from src.export_png import terminal_image


class ScreenshotTest(unittest.TestCase):
    # The first cell has reverse video. The other two have explicit text and background colors.
    frame = dict(columns=3, rows=1, crop=[0, 0, 3, 1], ansi="\x1b[7m \x1b[0;38;2;82;135;153m#\x1b[48;2;0;34;78m ")

    def test_screenshot_foreground_keeps_plot_colors(self):
        shot, text = terminal_image(self.frame, "#21FF21")
        plot, _ = terminal_image(self.frame, "#e5e5e5")
        self.assertEqual(text, " #")
        self.assertEqual(shot.getpixel((0, 0)), (33, 255, 33))
        self.assertEqual(plot.getpixel((0, 0)), (229, 229, 229))
        explicit = (shot.width // 3, 0, shot.width, shot.height)
        self.assertEqual(shot.crop(explicit).tobytes(), plot.crop(explicit).tobytes())
