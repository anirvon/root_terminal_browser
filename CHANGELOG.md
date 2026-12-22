# Release history

## 0.5.5

- Rust now prepares the PNG descriptions and image dimensions for ROOT plots. The terminal renderer uses the same integer aspect ratios and measures its font to set the final image size.
- Check the 64 million pixel limit after padding and rounding the dimensions of a terminal plot.
- Run the random terminal test in Rust with `make monkey`. Use `make monkey REPLAY=path/to/trace.json` to repeat a saved session, including a session from the Python test.
- Test all four color modes in `make release-tests`. Keep the default seed for the first session and use fresh seeds for the other three.

## 0.5.4

- Save PNG files when the file system rejects both the rename and the hard link between directories. The browser still protects existing files and symbolic links.
- Show the destination directory if the browser cannot write a PNG. Keep the end of a long path visible.
- Create a temporary directory for each ROOT export. You can save again after the system removes old temporary directories.
- In a saved canvas, recognize the title that ROOT adds to a `TMultiGraph`. List other text boxes that the preview cannot show.
- Rust now manages temporary directories for ROOT exports and checks the screenshot text color. The Rust terminal tests also check rebin prompts and retries after a save fails.

## 0.5.3

- Open objects with a slash or an invalid UTF-8 byte in the key name. The browser shows each invalid byte as `?` in names, titles, and labels.
- Keep the other plots visible when a layer has no data on a log scale. Exclude automatic frames and titles from the list of omitted objects.
- Press `q` during a PNG save to quit after it succeeds. The browser stays open if the save fails. Ctrl+C stops the reader and the ROOT export.
- Keep the browser open when you type `q` in a projection or profile prompt.
- Rust now selects the PNG file name and writes the file with the default permissions of the destination directory.
- Use whole-number bin widths for integer branches to prevent false peaks. Use scientific notation for very large counts.
- Run `make terminal-rust` to check these changes in the terminal.
- Run `./tools/prepare_release.sh X.Y.Z` to update the version, changelog, and screenshots and run the release tests.

## 0.5.2

- Press `Shift+S` to save a PNG of the full browser. Press `s` to save the plot alone.
- Set `ROOT_BROWSER_SCREENSHOT_FG` to select the text color for screenshots.
- See the [README](README.md) for dependencies and installation. The [user manual](docs/manual.md) gives instructions for each feature.
- Run `make screenshots` to update the examples in both documents with the browser's screenshot command.

## 0.5.1

- Select a saved `TCanvas` to see its preview and object count without expanding the navigator. Press Enter or Right to list its contents. The preview stays visible when you close the list.
- In the [sample file](examples/browser-demo.root), select `energy_overlay` to compare the proton and pion dE/dx peaks. The proton peak is on the left. The pion peak on the right is three times as high.

## 0.5.0

- Move past a saved `TCanvas` without opening it. Press Enter or Right to open it and see its object count.
- Preview the pads of a saved canvas together. Compare plots on the same axes in a pad. Try `detector` and `energy_overlay` in the sample file.
- Try the `std::vector<double>` branch `trees/Events/hit_energy_GeV` in the sample file.
- Press Backspace or Esc to leave a live profile or projection, close file information, or go back in the navigator.
- Select a saved `TProfile` in a ROOT file or canvas to see bin means and error bars. Empty bins stay blank.
- Press `Shift+P` on a 2D histogram to see its X or Y profile. Press `p` to see the projection of the same band.
- Save the terminal view or the profile alone as a PNG.
- Try the saved profile in the [sample file](examples/browser-demo.root) and in its `detector/calibration` pad.
- Fixed a highlight that could miss the pointer at a fixed aspect ratio. A peak that moves into a narrow band now appears only once.

## 0.4.0

- Press `p` on a 2D histogram to project a band onto X or Y. Move the band with the mouse or arrow keys. Change its width while you view the projection.
- Save both plots in a terminal PNG or use PyROOT to save the projected histogram alone as a PNG.
- Adjusted the bin widths in both sample files so that the bin edges align with the default ROOT ticks on linear axes.
- Fixed a display error that could extend a bar or a color into an adjacent histogram bin.
- Aligned graph points and error bars with the Y ticks. Corrected tick labels for small values and narrow ranges.
- Moved the statistics box to the corner that covers the least bar area on 1D histograms.
- Kept counts and the end of the selected object path visible in narrow windows.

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
