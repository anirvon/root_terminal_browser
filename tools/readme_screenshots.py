"""Run make screenshots to update the README images with the browser's Shift+S command."""

from contextlib import contextmanager
import os
from pathlib import Path
import shutil
import tempfile

from PIL import Image

from terminal_views import PROJECT, viewer_session


@contextmanager
def sample_file():
    # The navigator shows the absolute path. Use the same short path on every machine.
    path = Path("/tmp/browser-demo.root")
    with path.open("xb") as stream:
        try:
            stream.write((PROJECT / "examples/browser-demo.root").read_bytes())
            stream.flush()
            yield path
        finally:
            path.unlink()


def screenshot(terminal, target, *labels):
    frame = terminal.wait_for(*labels, "S screenshot", absent=("Saved ", "Reading ROOT data..."))
    terminal.keys("S", "Enter")
    terminal.wait_for("Saved ", target.name)
    with Image.open(target) as image:
        if image.info["Description"] != frame.rstrip():
            raise RuntimeError(f"The screenshot does not match the terminal view for {target.name}.")
        image.verify()


@contextmanager
def demo(folder, path):
    with viewer_session(folder, path) as terminal:
        terminal.tmux("resize-window", "-x", "126", "-y", "36")
        terminal.wait_for("11 points", "-" * 42 + "+" + "-" * 83)
        yield terminal


def capture(folder, path):
    with demo(folder, path) as terminal:
        keys = terminal.keys
        screenshot(terminal, folder / "response-browser.png", "TGraphAsymmErrors", "11 points")
        keys("End", "Up", "Enter")
        screenshot(terminal, folder / "energy_overlay-browser.png", "> - energy_overlay;1", "* Pions", "o Protons")
    with demo(folder, path) as terminal:
        keys, wait = terminal.keys, terminal.wait_for
        keys(*(["Down"] * 6))
        screenshot(terminal, folder / "detector-browser.png", "> + detector;1", "o profile", "o Channel B")

        # Expand each pad so the map example shows the full canvas structure.
        keys("Enter")
        wait("> - detector;1", "+ spectrum [TPad]")
        for pad, steps in [("spectrum", 1), ("correlation", 2), ("waveform", 3), ("voltage", 2), ("calibration", 2), ("comparison", 3)]:
            keys(*(["Down"] * steps))
            wait(f">   - {pad} [TPad]")
        keys("Down")
        wait(">     - channels", "* B [TGraph]")
        keys("Home", *(["Down"] * 10))
        wait("detector;1/correlation/energy", "40x40 bins")
        keys("z", "i")
        screenshot(terminal, folder / "energy-browser.png", "COLZ  Energy response", "Std Dev y")

    with demo(folder, path) as terminal:
        keys, wait = terminal.keys, terminal.wait_for
        keys("Down", "Down", "Down", "Down", "Enter")
        wait("> - trees;1", "Events;1")
        keys("Right")
        wait("7 branches", "hit_energy_GeV")
        keys("Right", "Down", "Down", "Down", "Down")
        wait("Events;1/hit_energy_GeV", "Values 7143")
        # Leave room for the vector type beside the branch name.
        terminal.tmux("resize-window", "-x", "150", "-y", "36")
        wait("hit_energy_GeV [std::vector<double>]")
        keys("i")
        screenshot(terminal, folder / "hit_energy_GeV-browser.png", "std::vector<double>", "Entries 2048", "Std Dev")
        terminal.tmux("resize-window", "-x", "126", "-y", "36")
        wait("-" * 42 + "+" + "-" * 83)
        keys("Home", "Down", "Down", "Down", "Enter")
        wait("> - maps;1", "# energy;1")
        keys("Right")
        wait("maps;1/energy;1", "40x40 bins")
        keys("p", "y", "3", "Enter")
        screenshot(terminal, folder / "energy-projY-19-21-browser.png", "Projection Y", "X bins 19-21", "Std Dev", "Entries 671")
        keys("BSpace", "P", "x", "5", "Enter")
        screenshot(terminal, folder / "energy-profileX-18-22-browser.png", "Profile X", "Y bins 18-22", "Std Dev y", "Entries 960")


def main():
    os.environ["ROOT_BROWSER_SCREENSHOT_FG"] = "#21FF21"
    with tempfile.TemporaryDirectory() as temporary, sample_file() as path:
        folder = Path(temporary)
        capture(folder, path)
        for source, name in [("response", "asymmetric-graph"), ("hit_energy_GeV", "vector-branch"),
                             ("detector", "detector-overview"), ("energy", "detector-canvas"), ("energy_overlay", "energy-overlay"),
                             ("energy-projY-19-21", "energy-projection-y"), ("energy-profileX-18-22", "energy-profile")]:
            output = PROJECT / "docs/images" / f"{name}.png"
            shutil.copyfile(folder / f"{source}-browser.png", output)
            print(output.relative_to(PROJECT))


if __name__ == "__main__":
    main()
