"""Check that the release audit detects changes to the input, including temporary changes."""

from pathlib import Path
import tempfile
import unittest

from input_integrity import unchanged_input


class InputAuditTest(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.path = Path(directory.name) / "original.root"
        self.path.write_bytes(b"original contents")

    def test_reads_and_sibling_output_are_allowed(self):
        with unchanged_input(self.path):
            self.assertEqual(self.path.read_bytes(), b"original contents")
            self.path.with_suffix(".png").write_bytes(b"export")

    def test_detects_a_writable_handle_without_a_content_change(self):
        with self.assertRaisesRegex(AssertionError, "close after write access"):
            with unchanged_input(self.path), self.path.open("r+b"):
                pass

    def test_detects_a_write_even_if_the_original_bytes_are_restored(self):
        original = self.path.read_bytes()
        with self.assertRaisesRegex(AssertionError, "modify"):
            with unchanged_input(self.path):
                self.path.write_bytes(b"changed")
                self.path.write_bytes(original)

    def test_detects_a_rename_even_if_the_original_inode_returns(self):
        sibling = self.path.with_suffix(".tmp")
        with self.assertRaisesRegex(AssertionError, "move"):
            with unchanged_input(self.path):
                self.path.rename(sibling)
                sibling.rename(self.path)
