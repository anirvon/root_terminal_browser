# ROOT browser priorities

## Move work from Python to Rust

- [x] Select the PNG file name, protect existing files, and write the PNG in Rust.
- [x] Create and remove the temporary directory for each ROOT export in Rust. Check the screenshot text color in Rust.
- [x] Move the terminal tests for rebin prompts and failed saves to Rust.
- [x] Move the random input test to Rust. Keep the seed, event count, and replay of saved JSON traces.
- [x] Move native PNG descriptions and canvas dimensions to Rust. Compare the text and image sizes for histograms, graphs, and profiles. Check rounding for portrait and landscape images.
- [ ] Check how ROOT sets the margins, visible bins, and axis limits before you move the statistics box position calculation to Rust. Compare the pixels in both outputs.
- [ ] Move terminal layout and resize checks to Rust. Then move keyboard and navigation tests from `tests/terminal_views.py` in small groups. Keep the pixel checks in Pillow until last.
- [ ] Evaluate Rust libraries for terminal text, fonts, and PNG output. Compare dependencies and image quality before you replace the current renderer.

For each test, introduce a fault in a temporary copy of the viewer. Check that both tests detect the fault before you remove the Python test. Keep uproot for file access and PyROOT for native canvas drawing.

## Saved canvases

- [x] Open a saved `TCanvas` as a group. Let the user open each `TPad` and select its histograms and graphs.
- [x] Keep the order of objects in each pad. Show the class and the project link for each unsupported object.
- [x] Preview the saved pad layout and show several plots on the same axes.

## Other 1D and 2D objects

- [ ] Display text bin labels from `TAxis::fLabels` in the terminal and in PNG files. Use the stored bin numbers. Check partial labels, wide characters, rebinning, and projections.
- [x] Show the bin means and errors of a saved `TProfile`. Keep empty bins distinct from bins with a mean of zero.
- [x] Show an X or Y profile of a selected band of a 2D histogram.
- [ ] Use a color map for a `TProfile2D`. Keep empty bins distinct from bins with a mean of zero.
- [ ] Show a `TEfficiency` with its lower and upper errors.
- [ ] Open `THStack`, `TList`, and `TObjArray` as groups.

## Deferred graphs

3D objects are outside the current scope. This includes `TH3` and graphs that store X, Y, and Z coordinates. Keep the following options for a later review.

- [ ] Read `TGraph2D`, `TGraph2DErrors`, and `TGraph2DAsymmErrors`. Keep the X, Y, and Z coordinates and their error arrays together.
- [ ] Show the points in the XY plane. Use the existing color scale for Z. Leave the space between points empty.
- [ ] Let the user switch between the XY, YZ, and ZX planes. Move the axis titles, log settings, and error bars with the coordinates.
- [ ] Check the terminal view and both PNG outputs with unequal lower and upper errors on all three axes.

## Other deferred graph classes

- [ ] Show the displaced ends of error bars in `TGraphBentErrors`.
- [ ] Show the separate sets of Y errors in `TGraphMultiErrors`.
- [ ] Show angle and radius for `TGraphPolar` and the stored quantiles for `TGraphQQ`.
- [ ] Connect the vertices of a `TCutG` in the stored order.
