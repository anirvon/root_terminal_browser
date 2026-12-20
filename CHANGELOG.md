# Release history

## 0.3.1

- Move past ROOT directories without opening them. Press Enter to open or close a directory. Right opens it. Left or Backspace closes it.
- See how many objects a directory contains before you open it. The count includes each subdirectory once.

## 0.3.0

- Open saved `TCanvas` objects and nested `TPad` objects without PyROOT. Select a histogram or graph to view it or save it as a PNG.
- Browse objects in their saved order. Select an unsupported object to see its class and a link to the GitHub project.
- Try the six pads in the `detector` canvas in [the sample file](examples/browser-demo.root). The sample includes a line and a legend that the browser cannot display.
- See the required and optional dependencies for each task in the [README](README.md#dependencies).

## 0.2.0

- View `TGraph`, `TGraphErrors`, and `TGraphAsymmErrors` in the terminal. The browser keeps the lower and upper errors on each axis.
- Open a `TMultiGraph` to select its graphs one at a time.
- Use log scales, the statistics box, and both PNG outputs with graphs.
- See the class name and a link to the GitHub project when the browser cannot display an object type.
- Open `examples/browser-demo.root` to try the supported objects and see examples of unsupported types.

## 0.1.0

- Browse ROOT directories, 1D and 2D histograms, and numeric tree branches.
- Change the axis scales and aspect ratio, show statistics, and group adjacent bins in a 1D histogram.
- Save the terminal plot or a ROOT canvas as a PNG.
