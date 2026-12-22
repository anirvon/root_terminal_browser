# ROOT browser priorities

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
