# ROOT terminal browser

Explore CERN ROOT files in a Linux or WSL2 terminal. Browse histograms, graphs, trees, and saved canvases **without a CERN ROOT installation**.

## Dependencies

| Task | What you need |
| --- | --- |
| **Build** (required) | Python 3.8 or later, Rust and Cargo 1.75 or later, a C compiler, and a linker. Use Git to clone the project. |
| **Browse** (required) | Python 3.8 or later with `uproot>=5.2,<6`, `awkward>=2.5,<3`, and `numpy>=1.23`. |
| **Save terminal PNGs** (optional) | `Pillow>=9.2`, `pyte>=0.8.2,<0.9`, and DejaVu Sans Mono (regular and bold). |
| **Draw PNGs with ROOT** (optional) | `Pillow>=9.2` and PyROOT. Run `python3 build.py --with-root`. |

`python3 build.py` installs the [Python packages](requirements.txt) for browsing and terminal PNGs. Cargo builds the [Rust dependencies](Cargo.toml).

## Install and run

**1. Install the build tools and fonts** on Ubuntu or WSL2 Ubuntu.

```sh
sudo apt install git python3 build-essential fonts-dejavu-core curl
```

**2. Install Rust and Cargo** if you do not have version 1.75 or later.

```sh
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal
. "$HOME/.cargo/env"
```

**3. Build the browser and open the sample file.**

```sh
git clone https://github.com/anirvon/root_terminal_browser.git
cd root_terminal_browser
python3 build.py
./target/release/root-browser examples/browser-demo.root
```

To open your own file, replace `examples/browser-demo.root` with its path. See the [user manual](docs/manual.md) for [build options](docs/manual.md#build-options-and-python-environment) and [how to run from any directory](docs/manual.md#3-run-from-any-directory-optional).

## Try the sample

Use **Up** and **Down** to preview objects. Press **Enter** to open or close a group, **Backspace** to go back, and **q** to quit.

### Preview a saved canvas

Select `detector` to see all six pads. Press **Enter** to explore individual plots.

![Six detector plots in a saved canvas with the navigator on the left](docs/images/detector-overview.png)

### Move a projection across a 2D histogram

Open `maps` and select `energy`. Press **p**, **y**, **3**, then **Enter**. Use **Left** and **Right** to move the three-bin band. Press **i** for statistics or **Shift+P** for the profile of the same band.

![The selected X bins in blue and their Y projection on the right](docs/images/energy-projection-y.png)

## More features

- [Rebin a histogram](docs/manual.md#rebin-a-1d-histogram), change the [axis scales](docs/manual.md#use-log-scales), or inspect a saved [profile](docs/manual.md#profiles).
- View [graphs with asymmetric errors](docs/manual.md#graph-display) and [tree branches with scalars, arrays, or vectors](docs/manual.md#trees-and-numeric-branches).
- Press **s** to [save a plot](docs/manual.md#save-a-png) or **Shift+S** to [capture the full browser](docs/manual.md#capture-the-full-browser) as a PNG.

[User manual](docs/manual.md) · [Keyboard controls](docs/manual.md#controls) · [Release history](CHANGELOG.md) · [Planned work](TODO.md) · [Release tests](docs/manual.md#release-tests)

## License

The browser uses the [MIT License](LICENSE). The bundled `root-axis` library uses the [GNU LGPL 2.1 or later](crates/root-axis/LICENSE). See [Third-party notices](THIRD_PARTY_NOTICES.md).
