# Third-party notices

The [MIT License](LICENSE) applies to the browser application. The following components have their own terms.

## ROOT axis calculations

The local `root-axis` library contains a Rust adaptation of the numeric division and label rules in ROOT. The upstream copyright holders are Rene Brun and Fons Rademakers, copyright 1995–2000. The upstream authors list Rene Brun for `THLimitsFinder` and Rene Brun and Olivier Couet for `TGaxis`. [THLimitsFinder source](https://github.com/root-project/root/blob/v6-40-00/hist/hist/src/THLimitsFinder.cxx) · [TGaxis source](https://github.com/root-project/root/blob/v6-40-00/graf2d/graf/src/TGaxis.cxx)

The adaptation uses Rust data types, handles numeric limits, and returns tick positions and labels for a terminal display. The library uses the GNU Lesser General Public License, version 2.1 or any later version. It comes without warranty. [Library source](crates/root-axis/src/lib.rs) · [License text](crates/root-axis/LICENSE) · [ROOT license notice](https://github.com/root-project/root/blob/v6-40-00/LICENSE)

## Cividis colors

Jamie R. Nuñez, Christopher R. Anderton, and Ryan S. Renslow developed Cividis. The terminal and the ROOT canvas use eight evenly spaced samples of the 256-color Matplotlib table. Each RGB channel is rounded to an 8-bit integer. [Cividis paper](https://doi.org/10.1371/journal.pone.0199239) · [Matplotlib 3.8.4 color table](https://github.com/matplotlib/matplotlib/blob/v3.8.4/lib/matplotlib/_cm_listed.py)

This distribution includes the license for the Matplotlib table and the original Cividis project's notice. [Matplotlib license](licenses/matplotlib.txt) · [Battelle license](licenses/cividis.txt) · [Original Cividis project](https://github.com/pnnl/cmaputil)

## Binary distribution

The executable includes the `root-axis` library. When you distribute a binary, include the application license, the notices above, and the notices for the dependencies in that build. To use the source distribution option in section 6(a) of the LGPL, supply the complete corresponding source for the library and the application, including the dependency source and build scripts needed to rebuild the executable with a modified library. [LGPL section 6](crates/root-axis/LICENSE)
