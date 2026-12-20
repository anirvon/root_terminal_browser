"""Create a small ROOT file for the terminal browser."""

import argparse
from pathlib import Path

import numpy as np
import uproot
from uproot.writing.identify import to_TAxis, to_TH2x


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path, help="Path for the new ROOT file")
    output = parser.parse_args().output
    rng = np.random.default_rng(1729)
    energy = rng.normal(5.0, 0.7, 8192)
    with uproot.create(output) as root:
        # The default ROOT ticks on both energy axes are 0.2 GeV apart.
        bins = 40
        counts, edges = np.histogram(energy, bins=bins, range=(1, 9))
        root["spectra/energy"] = counts, edges
        events = root.mktree("Events", {"energy_GeV": "float64", "channel": "int32"})
        events.extend({"energy_GeV": energy, "channel": rng.integers(0, 8, len(energy), dtype=np.int32)})
        measured = energy + rng.normal(0.0, 0.45, len(energy))
        x_bin, y_bin = np.searchsorted(edges, energy, side="right"), np.searchsorted(edges, measured, side="right")
        contents = np.zeros((bins + 2, bins + 2))
        np.add.at(contents, (y_bin, x_bin), 1)
        inside = (x_bin > 0) & (x_bin <= bins) & (y_bin > 0) & (y_bin <= bins)
        x, y = energy[inside], measured[inside]
        root["spectra/energy_response"] = to_TH2x(
            "energy_response", "Energy response", contents.ravel(), len(energy), len(x), len(x),
            x.sum(), x @ x, y.sum(), y @ y, x @ y, None,
            to_TAxis("xaxis", "Generated energy [GeV]", bins, 1, 9),
            to_TAxis("yaxis", "Measured energy [GeV]", bins, 1, 9),
            to_TAxis("zaxis", "Events per bin", 1, 0, 1),
        )


if __name__ == "__main__":
    main()
