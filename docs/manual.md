# ROOT terminal browser user manual

[Project home](../README.md) · [Sample ROOT file](../examples/browser-demo.root) · [Release history](../CHANGELOG.md)

Use the left pane to select a ROOT object. The right pane shows its contents. All examples in this manual use synthetic data. The browser reads the input file and keeps changes to plots in memory.

| Task | Go to |
| --- | --- |
| Set up the browser | [Dependencies](#dependencies) · [Build and run](#build-and-run) · [Python environment](#build-options-and-python-environment) |
| Find an object | [Sample file](#explore-the-sample-file) · [Navigator](#navigator) · [Controls](#controls) |
| Inspect stored plots | [Canvases and pads](#saved-canvases-and-pads) · [Graphs](#graph-display) · [Histograms](#histogram-display) · [Trees and branches](#trees-and-numeric-branches) |
| Analyze a 2D histogram | [Color map](#read-a-2d-color-map) · [Projection](#project-a-band-of-a-2d-histogram) · [Profiles](#profiles) |
| Adjust the view | [Rebin](#rebin-a-1d-histogram) · [Statistics](#statistics) · [Aspect ratio](#aspect-ratio) · [Log scales](#use-log-scales) |
| Save an image | [Screenshot or plot](#save-a-png) · [README images](#update-the-readme-images) |
| Check the software | [Resource use](#resource-use) · [Release tests](#release-tests) · [Prepare a release](#prepare-a-release) |

## Dependencies

### Required

| Task | Requirements |
| --- | --- |
| Browse files | A Linux terminal or WSL2 Ubuntu, Python 3.8 or later, `uproot>=5.2,<6`, `awkward>=2.5,<3`, and `numpy>=1.23`. |
| Build from source | Python 3.8 or later, Rust and Cargo 1.75 or later, a C compiler, and a linker. The clone command also needs Git. |

You can browse files and open saved canvases without a CERN ROOT installation. The default build command, `python3 build.py`, installs the three reader packages and two packages for PNG export. See [requirements.txt](../requirements.txt).

Cargo builds the local `root-axis` crate and the external crates in [Cargo.toml](../Cargo.toml). These are `crossterm`, `mio`, `rustix`, `signal-hook`, `signal-hook-mio`, `serde`, `serde_json`, and `unicode-width`. [Cargo.lock](../Cargo.lock) specifies the exact versions.

### Optional features and tools

| Task | Additional requirements |
| --- | --- |
| [Save a screenshot or terminal plot](#save-a-png) | `Pillow>=9.2`, `pyte>=0.8.2,<0.9`, and the regular and bold DejaVu Sans Mono fonts. On Ubuntu, run `sudo apt install fonts-dejavu-core`. |
| Save a ROOT plot as a PNG | `Pillow>=9.2` and CERN ROOT with its Python bindings (PyROOT). Run `python3 build.py --with-root`. |
| Create the sample files | The full sample needs NumPy and PyROOT. The small sample needs NumPy and uproot. Both files are in the repository. |
| Detect terminal colors | The browser uses `tput` (Ubuntu package `ncurses-bin`) if the terminal settings do not specify the color mode. |
| [Update the README images](#update-the-readme-images) | Terminal PNG support, GNU Make, and tmux. |
| Run all [release tests](#release-tests) | Both PNG options, Python 3.9 or later, GNU Make, GNU coreutils, tmux, util-linux, and Valgrind. |

Use Python 3.10 or later for a new installation with PyROOT. The available ROOT wheels depend on your Python version and platform.

## Build and run

### 1. Check the build tools

Build the browser in your own account. Use a directory where you can write files. On a cluster, load the site's compiler module if needed. On Ubuntu, you can install the build tools and `curl` for the Rust installer with this command.

```sh
sudo apt install git python3 build-essential fonts-dejavu-core curl
```

If you need Rust and Cargo, install the minimal Rust toolchain in your account.

```sh
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal
. "$HOME/.cargo/env"
```

The build script looks for Cargo on `PATH`, then in `$CARGO_HOME/bin` (default `~/.cargo/bin`). If your shell selects an older system Cargo, run `. "$HOME/.cargo/env"` before the build.

### 2. Clone, build, and open the sample file

Run these commands from the directory where you want to keep the project.

```sh
git clone https://github.com/anirvon/root_terminal_browser.git
cd root_terminal_browser
python3 build.py
./target/release/root-browser examples/browser-demo.root
```

### 3. Run from any directory (optional)

Run these commands once from the project directory to add `root-browser` to your Bash `PATH` and check the installed version.

```bash
printf 'export PATH=%q:"$PATH"\n' "$PWD/target/release" >> ~/.bashrc
source ~/.bashrc
root-browser --version
```

You can now open your own file from any directory.

```sh
root-browser "/path/to/data.root"
```

### Build options and Python environment

If a previous build stopped with an `ensurepip` error, keep the partial `.venv` and run `python3 build.py` again. You can do this without `sudo`.

The script reuses a working project environment. To create one, it uses Python's `venv` and `ensurepip`, or an installed `virtualenv`. If these tools are missing, it downloads a fixed version of PyPA's standalone `virtualenv` and checks its SHA-256 digest before use. The Ubuntu packages `python3-venv` and `python3-pip` are optional. For a first build on a host with restricted network access, provide one of the local environment tools and access to the required Python packages and Cargo crates.

The default build installs the packages in `requirements.txt` and builds the release executable. It supports browsing and terminal PNG export. To use ROOT to draw the selected plot for PNG export, run `python3 build.py --with-root` from the project directory. This command uses PyROOT if the project environment can import it. Otherwise, it installs CERN's `ROOT` wheel. The default build keeps an existing PyROOT installation. The older `--without-root` flag selects the default build. [CERN ROOT installation options](https://root.cern/getroot/)

The script uses `.venv` by default. If `findmnt` (Ubuntu package `util-linux`) detects a Windows drive such as `/mnt/c`, the script installs the Python packages on the WSL Linux filesystem to speed up startup. Each such checkout has its own environment under `~/.local/share/root-terminal-browser`, or under `$XDG_DATA_HOME/root-terminal-browser` if set. The `.root-browser-venv` link points to the environment used by the build. To update an older checkout, run the build script once.

Cargo includes the Python reader in the executable. A binary in the project's `target/` directory finds the environment through `.root-browser-venv`, even when you start it from another directory. It also supports older checkouts that use `.venv`. A standalone copy uses `python3` from your `PATH`. To select an interpreter for either case, set `ROOT_BROWSER_PYTHON` to the full path of the Python executable.

## Explore the sample file

The sample file contains synthetic detector data. The first plot shows a graph with asymmetric error bars. Press `i` to see its statistics. Use Up and Down to select a directory. Press Enter to open it. Press `q` to quit.

| Group | What to try |
| --- | --- |
| `graphs` | Compare a graph without errors and a graph with symmetric errors. Open `channels` to see the members of a `TMultiGraph`. |
| `spectra` | Select one of the five 1D histogram classes. Press `r` to group bins. |
| `maps` | Select `energy`. Press `z` to change the color scale, `p` for a projection, or `Shift+P` for a profile. |
| `trees` | Open `Events` to compare scalars, arrays, and a `std::vector<double>`. Open `Timing` or `Energy` to see a tuple. |
| `profile` | See the mean signal in each bin of generated energy. |
| `detector` | Select the canvas to see six pads. Press Enter and select `calibration` to see a graph and a profile on the same axes. |
| `energy_overlay` | Compare the pion and proton dE/dx peaks on one pad. |
| `unsupported` | Select the stored string to see the class name and project link. |

You can also open `examples/axis-demo.root` to inspect the original energy histogram, response map, and event tree.

### Create a new sample file

The default build can open both sample files. To create a new copy of the full sample, install PyROOT with `python3 build.py --with-root`. Then run `.root-browser-venv/bin/python examples/make_browser_demo.py demo.root`. Use a new output name. To create the smaller sample with uproot, run `.root-browser-venv/bin/python examples/make_demo.py axes.root`.

## Navigator

Directories start closed. The number in parentheses is the number of objects directly in the directory. For example, `+ spectra;1 [TDirectory] (5)` contains five objects. Each subdirectory counts as one object. Each saved cycle has its own row. If the browser cannot read the count, it omits the number.

Press Enter to open a directory. Press Down to select its first object. To close the directory from a plot, press Backspace once to select the directory and again to close it. The directory stays closed when you move past it again.

Trees, split branches, pads, and multigraphs still open when you select them. You can use Left, Backspace, Esc, and Enter while a group loads. The browser applies your last choice when the listing arrives.

The navigator shows the ROOT version from the file header and up to two rows of the absolute file path. Press `I` to read the full path. A stored key includes its cycle number, for example `energy;1`.

An object name can contain a slash. The browser uses the position of the key in its directory to open the object. Each invalid UTF-8 byte in a name, title, or label appears as `?`. You can select two different objects even if their names look the same.

| Symbol | Meaning |
| --- | --- |
| `>` | Selected row. The text and background colors are reversed. |
| `+` or `-` | Closed or open group |
| `#` | Histogram |
| `*` | Graph or profile |
| `.` | Branch |
| `?` | Unsupported object type |

If the browser cannot display an object type, the right pane shows its class and a link to the [GitHub project](https://github.com/anirvon/root_terminal_browser). You can copy the address if your terminal cannot open the link. A read error has a separate message.

## Controls

The bottom rows show the available shortcuts. Each key is in bold. Color terminals also show the keys in blue or cyan. Press Shift with a letter to use its uppercase shortcut.

| Key | Action |
| --- | --- |
| Up, Down | Move the selection without expanding directories or canvases. Select a canvas, histogram, profile, graph, or numeric branch to see it in the right pane. |
| Right | Open a closed directory or group. If it is open, move to its first child. |
| Left, Backspace, Esc | In the navigator, close the selected group if it is open. Otherwise, move to its parent. |
| Backspace, Esc | Close file information or return from a live projection or profile to the 2D histogram. In a prompt, Backspace deletes a character and Esc cancels the prompt. |
| Enter | Open or close the selected directory or group. Retry the selected plot after a read error. |
| p | Start a live projection of a 2D histogram. Select the axis, type the number of bins, and press Enter. |
| Shift+P | Start a live profile of a 2D histogram. Select the axis and press Enter to use all visible bins. You can also type a width before you press Enter. |
| r | Rebin the displayed 1D histogram. Type the number of adjacent bins per group and press Enter. Press Esc to cancel. |
| u, U | Press lowercase u to undo one rebin. Press uppercase U to restore the original bins. |
| x, y, z | Toggle the selected axis between linear and base-10 log scales. On a 2D histogram, z controls the color scale. Graphs and 1D histograms use x and y. |
| 0 | Set all axes of the displayed plot to linear. This keeps the current binning. |
| a | Set the width-to-height ratio of the plot. Enter a ratio such as `4:3`, `1:1`, or `1.5`. Enter `auto` or leave the prompt empty to restore the default. Esc cancels. |
| s | Save the terminal plot pane as a PNG. Press Tab in the prompt to select the ROOT canvas. Enter saves. Esc cancels. |
| Shift+S | [Save the full browser as a PNG](#save-a-png). Enter saves the screenshot. Esc cancels. |
| i | Show or hide the statistics box. The setting applies to subsequent plots and PNG exports. |
| I | Show the complete file path, the ROOT version from the file header, and the current axis titles. Use Up and Down to scroll. Press Backspace or Esc to return. |
| Page Up, Page Down | Move one page. |
| Home, End | Move to the first or last visible item in the tree. |
| Shift + arrow keys | Scroll across or down the view when the terminal is small. |
| q | Quit when no prompt is open. If a PNG save is in progress, wait for it to finish. |
| Ctrl+C | Quit immediately. This cancels a PNG export in progress. |

### Small terminals

Use your terminal's usual font zoom shortcut. If fewer than 50 columns or 15 rows fit, scrollbars appear along the edges that need them. A block in reverse video marks your position on each track. Up and Down follow the selected row and keep your horizontal position, so you can browse successive plots. To inspect another part of the plot, hold Shift and press an arrow key, drag a scrollbar, or click its track to move one page. If both bars are visible, the mouse wheel scrolls vertically over the plot and horizontally over the bottom bar. A terminal PNG includes the full plot.

## Saved canvases and pads

Select a `TCanvas` to see the preview and the number of objects directly in the canvas. The navigator keeps the canvas closed. Press Down to go to the next object or press Enter or Right to list the contents.

### Preview all pads

Select `detector` in [the sample file](../examples/browser-demo.root). The preview uses the saved positions of the six pads.

![The six detector pads in the preview with the canvas closed in the navigator](images/detector-overview.png)

Press Enter and select a `TPad` to see its contents together in the right pane. A pad can contain other pads. Select an individual plot to use the plot controls and PNG export. To hide the list, select the canvas and press Enter, Left, Backspace, or Esc. The preview stays visible.

| Pad | What to try |
| --- | --- |
| `spectrum` | Select `energy`. Press `r` to group bins in the 1D histogram. |
| `correlation` | Select `energy`. Press `z` to change the color scale of the 2D histogram. Select `TLine` to see the message for an unsupported object. |
| `waveform` | Select `pulse` to see the graph without error bars. |
| `voltage` | Select `gain` to see symmetric error bars. |
| `calibration` | Select `response` to see asymmetric error bars. Select `profile` to see the mean signal and its error. |
| `comparison` | Open `channels` and select graph `A` or `B`. Select `legend` to see the message for an unsupported `TLegend`. |

### Compare two histograms on one pad

Select `energy_overlay` to compare two synthetic Gaussian peaks. The proton peak on the left has 100 counts at 2.05 MeV/cm. The pion peak on the right has 300 counts at 2.95 MeV/cm. Both use a standard deviation of 0.45 MeV/cm, so the peaks are two standard deviations apart.

The browser marks the top of each bar with `*` for pions and `o` for protons. A `%` means that both plots use the same terminal cell. The values can differ.

![Counts per bin versus dE/dx for pions and protons on the same axes](images/energy-overlay.png)

### Preview limits

The preview fits one set of axes to the data in each pad. It uses the saved log settings and the terminal plot symbols. Axis limits, colors, and line styles can differ from ROOT. The preview can show reference lines and use legend labels. You cannot open a line or a legend as a separate plot.

If the pads overlap or the terminal is too small, select a pad or plot in the navigator. The preview shows at most one color map per pad. On a log scale, the preview skips a layer that has no valid data. If no plot remains, the pad shows the reason.

The preview lists the classes of objects that it cannot draw. The list excludes the frame and the automatic title that ROOT adds to a plot. A separate text box still appears as `Omitted TPaveText`. All these objects stay in the navigator.

## Graph display

Select `response` at the top of the sample file. This graph has separate lower and upper errors on each axis. To inspect the graphs in a `TMultiGraph`, open `graphs` and select `channels`.

![The response graph with asymmetric X and Y errors](images/asymmetric-graph.png)

The browser uses the stored X and Y coordinates. Each `*` marks a point. The browser keeps points with the same X coordinate. Points in the same terminal cell share one marker. A marker stays visible where error bars cross it.

| Class | Error bars |
| --- | --- |
| `TGraph` | None. |
| `TGraphErrors` | The two sides of each error bar have the same length in data units. |
| `TGraphAsymmErrors` | Each axis has separate lower and upper errors. The browser uses all four values. |

A horizontal bar uses `-` and a vertical bar uses `|`. A `+` marks a crossing. Increase the terminal size or save a ROOT canvas to see short bars.

Press `x` or `y` to use a log scale. The browser hides points with a zero or negative coordinate on that axis. It clips error bars at the edge of the plot. Press `0` to restore linear scales. Graphs have no bins to group.

The text below the plot gives the number of finite points and the graph class. It also gives the visible count if the log scale hides points. The browser skips non-finite coordinate pairs and reports their count. Press `i` to see the mean and standard deviation of X and Y for all finite points. Each point has the same weight.

## Histogram display

The browser supports `TH1C`, `TH1S`, `TH1I`, `TH1F`, and `TH1D`. It also supports the corresponding `TH2` classes. Open `spectra` to compare the five 1D classes.

- For a stored 1D histogram, the horizontal scale uses the stored bin edges. The vertical scale shows the stored bin contents, including negative weights. The text below the plot gives the entry count and the underflow and overflow contents.
- Each `#` fills part of a bar. The browser uses the center of each terminal column to select its bin. If a narrow bin falls between column centers, the nearest column also includes that bin. A column that contains several bins shows their largest positive and largest negative contents.

The axes show numeric values. The browser does not display text labels for individual bins. For counts with a magnitude of 10¹⁵ or more, the browser uses scientific notation.

In narrow windows, `UF` means underflow, `OF` means overflow, `NF` means non-finite values, and `Vis` means visible points. If a full count does not fit, the browser asks you to widen the window.

### Rebin a 1D histogram

Press `r`, type a positive integer, and press Enter. For example, a group size of 3 on a 10-bin TH1D gives three bins. The content of the tenth bin goes into overflow. Each new bin spans the original edges of its group. The viewer adds bin contents and stored variances within each group. Each rebin acts on the current bins. All changes apply to the display in memory. [ROOT Rebin reference](https://root.cern.ch/doc/v636/classTH1.html)

Press `u` to undo the last operation. Press `Shift+U` to restore the original bins.

## Trees and numeric branches

Select a `TTree`, `TNtuple`, or `TNtupleD` to list its branches. Select a numeric branch to see the distribution of its values.

The reader finds the range of finite values before it counts them. Each element of a fixed-size or variable-size numeric array contributes one value. A constant branch uses one bin. The text below the plot gives the number of tree entries, finite values, and skipped non-finite values.

- For an integer range of up to 100 consecutive integers, each integer has its own bin. For example, the range from 0 through 60 gives 61 bins. A missing integer leaves an empty bin.
- For a wider integer range, each bin covers the same number of integers. The last bin can extend above the maximum value. This bin can have fewer entries even for a uniform distribution.
- For floating-point values, the reader uses up to 50 equal-width bins. The last bin includes the upper limit. The reader also uses this method if an integer has a magnitude of 2⁵² or more. At that size, a double cannot represent all the edges halfway between integers.
- Open a split branch to browse its children. Selecting a string or other unsupported leaf displays a message.

### Inspect a vector of doubles

In [the sample file](../examples/browser-demo.root), open `trees`, then `Events`. Select `hit_energy_GeV`. Each event stores a C++ `std::vector<double>` with one energy per hit. Its length equals `n_hits`. The hit energies add up to `energy_GeV` for that event.

The histogram combines all 7,143 hit energies from 2,048 events. An empty vector adds no values. Select `energy_GeV` to see one value per event instead.

![The hit energy branch with 7,143 values from 2,048 events](images/vector-branch.png)

## Read a 2D color map

To get this view in the [sample file](../examples/browser-demo.root), open `detector`, then `correlation`, and select `energy`. Press `z` for a log color scale and `i` for statistics.

![The detector canvas with six pads and the energy response map in the correlation pad](images/detector-canvas.png)

Select a 2D histogram to see its COLZ view. The horizontal and vertical axes use the stored bin edges. The vertical strip on the right shows the Z palette. Read its numeric labels beside the strip and its axis title below the X title. Each shade has an ASCII character from `.:-=+*#@`. If multiple bins occupy one terminal cell, the cell shows the largest visible bin content. Empty bins are blank on a nonnegative map. A signed linear map includes zeros.

True-color terminals use Cividis, a dark-blue-to-yellow palette designed for readers with red–green color vision deficiency. The viewer uses an approximation on 256-color and basic color terminals. Monochrome terminals use the same characters and numeric legend. To select monochrome mode, run `NO_COLOR=1 ./target/release/root-browser FILE.root`. [Cividis design paper](https://arxiv.org/abs/1712.01662)

## Project a band of a 2D histogram

1. In the sample file, open `maps` and select `energy`.
2. Press `p`, then `y`. Type `3` and press Enter.
3. If the statistics are hidden, press `i`. The map stays on the left. For each Y bin, the histogram on the right shows the sum of the three selected X bins.
4. Move the pointer over the map or press Left or Right to move the band. Press Backspace or Esc to return to the map.

![Energy response and its Y projection for the three highlighted X bins](images/energy-projection-y.png)

The example uses X bins 19 to 21. The generated energy is at least 4.6 GeV and less than 5.2 GeV. The Y projection contains 671 entries.

### Select the axis and width

| Projection | Bins to sum | Move by one bin |
| --- | --- | --- |
| `x` | A horizontal band of Y bins | Up or Down |
| `y` | A vertical band of X bins | Right or Left |

The first band starts near the center of the map. The default width is one bin. The bin under the pointer is the first bin of the band. The band extends toward higher coordinates and stops at the last regular bin. The display shows the selected bin numbers and their coordinate interval. The lower edge is included. The upper edge is excluded.

- Press Space to pause or resume mouse tracking. You can still click or drag on the map when tracking is paused. Use the arrow keys for an exact selection if one terminal cell contains several bins.
- Press `+` or `-` to change the width by one bin. To set a new width, type a number and press Enter. Home and End move the start of the band to the first or last visible bin.
- Press `x` or `y` to switch the projection axis. To change log scales, press Backspace or Esc and set the scales on the original map.
- Press `i` to show or hide statistics for the projection. Press `s` to save both plots in a terminal PNG. Press Tab in the save prompt to save the projected histogram alone with PyROOT.

### Check the selected bins

The highlighted band shows only the bins that contribute to the projection. If several bins share a terminal cell, the band can hide data from adjacent bins. Use the bin numbers and the coordinate interval to check the selection. With the automatic aspect ratio, the band keeps a constant thickness on a linear axis with equal bins until it reaches the last bin. A fixed aspect ratio can give one bin an extra row or column. The band follows the displayed bin edges. This also applies to log axes and unequal bins.

If the band contains positive and negative weights, their sum can be zero. When all regular bins of the projection are zero, the browser shows a message beside the projection title if there is space. Check the underflow and overflow counts below the plot.

The browser sums the original bin contents and stored variances in memory. It keeps underflow and overflow on the projected axis. You can use projections without PyROOT. The same controls apply to a histogram inside a saved canvas.

## Profiles

### Read a saved TProfile

Select `profile` in [the sample file](../examples/browser-demo.root) or in the `detector/calibration` pad. Each `*` shows a bin mean. The vertical line shows the error for the [error option saved by ROOT](https://root.cern/doc/master/classTProfile.html). The plot keeps the full horizontal range. Bins with zero total weight are blank. A bin with a mean of zero and a nonzero total weight has a marker.

### Make a profile from a 2D histogram

To make a profile from a 2D histogram, select `maps/energy`. Press `Shift+P`, then `x` or `y`, then Enter.

| Axis | Horizontal axis | Vertical axis |
| --- | --- | --- |
| `x` | Generated energy | Mean measured energy in each bin of generated energy |
| `y` | Measured energy | Mean generated energy in each bin of measured energy |

The initial profile uses all visible regular bins on the other axis. Type `5` and press Enter to select five bins. Move the highlighted band with the mouse or arrow keys. Press `p` to see the sum for the same band. Press `Shift+P` to return to the profile. Press Backspace or Esc to return to the map.

![The energy map with five Y bins selected and the X profile on the right](images/energy-profile.png)

### Errors and statistics

Like [ROOT's ProfileX and ProfileY](https://root.cern/doc/master/classTH2.html), the browser uses bin centers and weights to calculate the mean and its standard error. A profile filled from the original event coordinates can give a different result. A band one bin wide has only one contributing coordinate, so its error is zero.

Press `i` to see the statistics. A saved profile shows the stored entry count. A live profile shows the effective entry count for the selection. `Filled` counts the bins with a defined mean. Press `s` to save the terminal view. Press Tab in the save prompt to save only the profile as a ROOT plot. Only this second option needs PyROOT.

## Plot settings

### Statistics

The statistics box starts hidden. The highlighted control at the upper right reads `[i] Show stats`. Press `i` to open the box. The control then reads `[i] Hide stats`. The first row shows the entries, followed by the mean and standard deviation. A 2D histogram has separate X and Y statistics. For a branch, entries count the finite values that filled the histogram. Stored histograms use their saved ROOT statistics. If ROOT must reconstruct the moments, the viewer weights the regular bin centers by their contents. A short terminal shows fewer rows in the box. A 2D map needs at least six plot rows to display the box. The ROOT canvas has room for the full box. [ROOT statistics box reference](https://root.cern/doc/master/classTPaveStats.html)

On a histogram, the box goes in the corner where it covers the smallest area of bars or filled bins. If two or more corners have the same score, the viewer tries the upper right first, then the upper left, lower left, and lower right. The terminal PNG uses the position on the screen. The ROOT canvas uses the same rule with its own box and axis dimensions. The X-axis title is centered below the plotted bins in both plot exports.

### Aspect ratio

Press `a`, type a ratio such as `4:3`, and press Enter. To restore the default, press `a` and then Enter.

The default aspect ratio fits the available space. A custom ratio applies to the area between the axes and stays in effect as you browse or resize the terminal. The viewer fits whole terminal cells. If the terminal does not report cell dimensions, the viewer assumes that each cell is twice as tall as it is wide. Both plot exports use the selected width-to-height ratio. The terminal plot PNG adds space around the plot pane as needed to keep all labels visible.

### Use log scales

Press `x` or `y` to change the corresponding scale. On a 2D histogram, press `z` to change how bin contents map to the palette. The axis title and units stay the same. A short log axis, such as 1 to 9 GeV, labels intermediate values at their logarithmic positions when space permits. A wider range uses powers of ten. If a tick scale factor or offset appears above the plot, apply it to the tick values to read the axis in its original units. On a coordinate axis that crosses or starts at zero, the log view starts at one tenth of the first positive edge.

Log Y on a 1D chart and log Z on a color map show positive contents only. If the selected axis has no positive range, press its key again or press `0` to restore linear scales. Opening a histogram starts a new view with its original bins and linear axes.

### Read the axis marks

Numeric axes use the stored ROOT division settings. A positive division count uses optimized intervals. A negative count forces the specified divisions. Log axes use powers of ten and intermediate ticks. The viewer honors the stored extra-log-label and exponent settings. A `+` marks a major tick, a colon marks a secondary tick, and a period marks a tertiary tick. When ticks share a terminal cell, the major tick has priority. Widen or enlarge the terminal to see more labels. [ROOT axis reference](https://root.cern/doc/master/classTGaxis.html)

## Save a PNG

| Image | Keys | Example file |
| --- | --- | --- |
| Full browser screenshot | `Shift+S`, Enter | `energy-browser.png` |
| Terminal plot pane | `s`, Enter | `energy-terminal.png` |
| Plot drawn by ROOT | `s`, Tab, Enter | `energy.png` |

The default output directory is your home directory. To select a different directory, type a path such as `~/plots` before you press Enter. The viewer creates the directory if necessary and remembers it until you quit. The status line shows the saved path. If a name already exists, the viewer adds a number, such as `energy-terminal-2.png`.

The PNG gets the same permissions as a new file in that directory. These permissions depend on your `umask` and the default access control list of the directory.

Some file systems prevent the browser from moving the completed PNG or making a hard link between directories. If both operations fail for this reason, the browser writes the PNG directly to a new file. Wait for the `Saved` message before you open the file. If the browser cannot write the file, the status line shows the error and the destination directory.

Press `q` after Enter to quit when the save succeeds. If the save fails, the browser stays open and shows the error. To cancel an export and quit immediately, press Ctrl+C.

### Capture the full browser

Press `Shift+S`. The browser captures the screen before it shows the directory prompt. Press Enter to save the image or Esc to cancel. This also works on a canvas, a directory, the file information screen, and an unsupported object.

The PNG includes the header, controls, and all panes in the current view. For a live projection or profile, it includes the map and the result. In a small terminal, it includes the full layout, even the parts outside the window. The browser keeps the original grid of terminal cells.

> **Before you share a screenshot**, check the file path and object names. The PNG also stores the displayed text in its description.

The browser cannot read the default text color of your terminal from the screen contents. Screenshots use light gray text on black by default. To use the green text in this manual, run this command before you start the browser.

```sh
export ROOT_BROWSER_SCREENSHOT_FG='#21FF21'
```

Use a color in `#RRGGBB` format. This setting changes only the default text color in screenshots. The plot palette, shortcut colors, and both `s` exports stay the same. Run `unset ROOT_BROWSER_SCREENSHOT_FG` to restore the default.

### Save a plot

Select an individual plot and press `s`. Choose one of the two outputs below. To save a canvas preview, press `Shift+S`.

- **Terminal plot pane** (default). Press Enter to save a file such as `energy-terminal.png`. The PNG captures the right pane as it appeared when you pressed `s`. It includes the plot, axis titles, ticks, labels, palette, and visible statistics box. The image preserves the pane dimensions and terminal color mode. It uses DejaVu Sans Mono and light text on black.
- **ROOT plot**. Press Tab, then Enter to save a file such as `energy.png`. PyROOT draws 1D histograms and branch histograms with `HIST`. It draws 2D histograms with `COLZ`. It draws graphs with points and their stored error bars. Both outputs use the current axis titles, log scales, and statistics box setting. When a positive bin reaches the upper limit of a linear 1D plot, the canvas adds the ROOT top margin (5% by default). For 2D histograms, both outputs use the eight ROOT COLZ color levels.

### Install the fonts

If terminal PNG export reports a missing font, copy `DejaVuSansMono.ttf` and `DejaVuSansMono-Bold.ttf` into `~/.local/share/fonts/`. On Ubuntu, the `fonts-dejavu-core` package contains both files. To use this directory with older versions of Pillow, set `export XDG_DATA_DIRS="$HOME/.local/share:${XDG_DATA_DIRS:-/usr/local/share:/usr/share}"` before you start the viewer.

### Update the README images

Run `make screenshots` from the project directory. The command builds the browser and updates the PNGs in [docs/images](images/). It sets the text color to `#21FF21` for these examples. It uses tmux to select each example and press `Shift+S`. The browser writes each PNG. You can use `Shift+S` in a normal terminal without tmux or PyROOT.

The command creates a temporary copy of the sample at `/tmp/browser-demo.root`. This keeps personal directory names out of the images. If that path already exists, the command stops and leaves the file unchanged.

## Resource use

These measurements apply to version 0.1.0 on WSL2 Ubuntu 22.04.5 with a Core i7-14700F, Python 3.10.12, NumPy 2.2.6, and uproot 5.7.8. The test used the release executable, the project Python environment on the Linux filesystem, and a 104-column by 28-row terminal. A temporary 15.4 MiB ROOT file contained a 40-bin TH1D, a TTree with 16 baskets of 65,536 doubles, and a dense TH2D with 1,024 bins on each axis.

| Operation | Elapsed time (ms) | Peak PSS (MiB) | CPU time (ms) | PSS at completion (MiB) |
| --- | ---: | ---: | ---: | ---: |
| Start the viewer and expand the first directory | 170.0 | 50 | 160 | 50 |
| Select the 40-bin TH1D | 2.5 | 50 | <10 | 50 |
| Histogram the branch with 1,048,576 entries | 65.6 | 62 | 60 | 55 |
| Select the dense TH2D | 60.0 | 72 | 60 | 63 |
| Show the statistics box on the dense TH2D | 0.4 | 63 | <10 | 63 |
| Save the TH1D as a terminal PNG | 44.4 | 59 | 40 | 59 |
| Save the TH1D as a ROOT canvas PNG | 691.8 | 496 | 630 | 59 |

Each table entry is the median of five runs. Elapsed time ends when the result appears in the terminal. Each export session used a fresh viewer and saved the terminal PNG first. The test kept the operating system file cache in place. CPU time includes all viewer threads and child processes. Its resolution was 10 ms. The median idle CPU time was zero ticks over ten 2-second observations.

Memory is proportional set size (PSS) for the viewer and its child processes, rounded to the nearest MiB in the table. Linux divides each shared page among the processes that use it. Other running programs can therefore change the readings. The profiler reads PSS about every 20 ms and at completion. A shorter peak can fall between samples. At the first directory listing, the Rust process used 1.2 MiB of the 50 MiB total. The viewer and reader had five threads.

The stripped release executable occupied 1.11 MiB on disk. In a separate installation test, a fresh default Python environment occupied 129.8 MiB in apparent size. Installing PyROOT with `--with-root` increased the same environment to 695.0 MiB. Both figures exclude the Rust build directory and the system Python installation.

The reader sends histogram and graph metadata as JSON. Graph coordinates and error arrays follow as little-endian doubles. For 1D histograms, the bin edges, bin contents, and stored variances follow as little-endian doubles. For 2D histograms, the reader uses this format for bin contents, stored variances, and any nonzero underflow and overflow rows or columns. The browser keeps these arrays in memory so it can move the projection band without another file read.

The terminal waits for keyboard input, mouse input, a reader reply, or a signal. The viewer sets `OPENBLAS_NUM_THREADS=1` for the reader if the variable is unset. Set this variable before starting the viewer to select a different thread count.

The reader keeps one container, such as the current tree or directory, to reuse its metadata. When you select a saved canvas, the reader loads the canvas and keeps it in memory while you browse its pads. It disables the uproot object and array caches and collects unused objects after each request. Returning to a plot can require another read. For a numeric branch, the reader keeps finite values for the bin count while the chunks fit in a 64 MiB budget. If they exceed the budget, it releases the chunks and reads the baskets again.

The viewer keeps the preview data for each open canvas or pad. It also keeps the preview of a closed canvas while you select that row. Each preview has a limit of 250,000 histogram cells and graph points in total, 512 objects, and 16 levels of nested pads. These limits do not apply when you select an individual plot.

### Repeat the measurements

Run the profiler with the project Python interpreter on Linux. It reads process data from `/proc`, starts the viewer in a pseudoterminal, sends keyboard input, and prints one JSON record for each operation. It creates the ROOT file and the PNG outputs in a temporary directory. The `--exports` option needs both [plot exports](#save-a-png).

```sh
"$(realpath .root-browser-venv)/bin/python" tools/profile_viewer.py --runs 5 --exports > target/profile.jsonl
```

## Prepare a release

Use Bash on Linux or WSL2 Ubuntu. Install the [release test dependencies](#release-tests) and build the project once with `python3 build.py --with-root`.

1. Add the release notes under `## Unreleased` above the latest version in [CHANGELOG.md](../CHANGELOG.md).
2. From the project directory, run the command below. Replace `0.5.3` with the new version. You can include the initial `v`.

```bash
./tools/prepare_release.sh 0.5.3
```

The [script](../tools/prepare_release.sh) updates the release heading, `Cargo.toml`, and `Cargo.lock`. It runs `make screenshots`, checks the version of the executable, and runs `make release-tests`. If a step fails, the script stops and keeps the changes. Correct the problem and run the same command again.

Review the changes with `git status` and `git diff`. The script leaves the commit, tag, and push to you.

## Release tests

Run the tests on Linux or WSL2 Ubuntu. On Ubuntu, install the test tools and fonts, then build with PyROOT for the export tests.

```sh
sudo apt install make coreutils tmux util-linux valgrind fonts-dejavu-core
python3 build.py --with-root
```

The unit and rendering tests use `timeout` from coreutils. The reader fuzz test needs Python 3.9 or later and `prlimit` from util-linux. The memory test uses Valgrind. The layout test uses `wcwidth`, which pip installs with pyte.

Use a temporary directory on the Linux filesystem, such as `/tmp`. The file audit uses Linux file notifications. The terminal tests start private tmux sessions and use a temporary home directory.

To run all checks before a release, use `make release-tests`. To see the available command without running tests, use `make help`. The terminal targets build the release executable from the current source. The test tools use the Python environment from `build.py`.

| Command | What the test checks |
| --- | --- |
| `make unit` | Rust and Python tests for ROOT keys, bins, graph points, errors, statistics, and tree branches. The reader also checks each object in the full sample file. |
| `make terminal` | Keyboard controls, color modes, branch selection, saved canvas navigation, live projections, saved and live profiles, asymmetric error bars, the link for unsupported objects, terminal restoration, screenshots, and both plot exports. |
| `make terminal-rust` | Rust tests for invalid UTF-8, object names and cycles, log plots with several layers, canvas titles, integer bins, large counts, prompt input, PNG permissions, failed saves, temporary directory cleanup, and exit during a save. |
| `make layout` | Cell positions of axes, tick labels, the palette, statistics boxes, and controls. The matrix covers TH1D and TH2D, all log-axis combinations, three aspect settings, four color modes, and six terminal sizes. Additional cases check long labels, wide characters, prompts during resize, and scrolling at 24×8 and 12×4. |
| `make integrity` | Input file integrity during navigation, rebinning, changes to the view, export, an export error, normal exit, Ctrl+C, and a failed open. The test uses writable and read-only files and opens them through a symbolic link. |
| `make fuzz` | Random bin contents, edges, rebin factors, axis settings, and plot dimensions in Rust. The Python reader receives random bytes, truncated and mutated ROOT files, and valid and invalid object paths. Each reader process has limits on time, memory, and output size. |
| `make monkey` | A random sequence of keystrokes, text, mouse reports, and resizes. The viewer must respond to controls after the sequence and restore the terminal on exit. |
| `make memory` | Valgrind checks the native viewer during the input integrity sessions. An invalid memory access or a definite or indirect leak fails the test. |

The `TH2` regression tests check which bin contains the center of each terminal cell. They check the pointer position at fixed aspect ratios and the colors of adjacent cells when several bins share a cell. The terminal test moves a band across a single filled bin and compares the highlight with the X and Y projections.

The input audit runs in the test process. It watches the input inode for changes and write access that ends with a close. It also watches the directory entry for removal or replacement. At the end it compares the file contents, file identity, size, permissions, ownership, link count, and modification and change times. The Rust random input test compares the bytes directly. The Python tests compare SHA-256 checksums. A read can update the access time, so the audit excludes it. Normal viewer sessions have no file watch or checksum calculation.

The default seed is 1729. A fuzz run uses 10,000 Rust cases and 100 mutated files. `make monkey` sends 1,000 events in one session. `make release-tests` runs that session and uses fresh seeds for the other three color modes. Each session prints its seed. To repeat one session, use its seed and event count.

```sh
make fuzz SEED=731 CASES=50000 FILES=500
make monkey SEED=731 STEPS=10000
```

If a rendering test fails, use the reported case seed with `make fuzz-render SEED=<case-seed> CASES=1`. A reader or monkey failure saves its input under `test-artifacts/`. The monkey test also saves the last screen it captured and prints the replay command. To repeat a saved case, use its path in the applicable command.

```sh
.root-browser-venv/bin/python tests/fuzz_reader.py --replay test-artifacts/reader-731-EXAMPLE
make monkey REPLAY=test-artifacts/monkey-731-EXAMPLE/trace.json
```

The Rust test can replay JSON traces from the Python test. To repeat an old session, use its trace. The same seed gives a different sequence in Rust.

Git excludes the build directory, local Python environments, failure artifacts, and ROOT or PNG files generated in the project root. The tests use the sample files in `examples/` and the regression files in `tests/data/`. They create other ROOT files in temporary directories. To regenerate the regression files, run `root -l -b -q tests/data/make_awkward.C` from the project directory.

---

[Back to the top](#root-terminal-browser-user-manual) · [Project home](../README.md) · [License](../README.md#license)
