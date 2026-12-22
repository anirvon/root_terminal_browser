// Run root -l -b -q tests/data/make_awkward.C from the project directory.
void make_awkward() {
    TFile names("tests/data/awkward-names.root?reproducible=awkward-names.root", "RECREATE");
    // Older files can have Latin-1 bytes in names, titles and labels. Two different names can look the same in the viewer.
    TH1D hist("hist", "Temp\351rature;T [\260C]", 4, 0, 4);
    for (auto name : {"plain", "\351nergie", "?nergie", "\303\251nergie", "a/b", "a", "pt:eta", "x;y", "with space", "cycle", "cycle"}) {
        hist.Fill(1);
        hist.Write(name);
    }
    names.Close();

    TFile values("tests/data/awkward-values.root?reproducible=awkward-values.root", "RECREATE");
    TH2D map("map", "Map", 3, 0, 3, 2, 0, 2);
    map.Fill(1, 1);
    map.Write();

    TH1D large("large", "Large", 4, 0, 4);
    large.SetBinContent(1, 1.2e20);
    large.SetBinContent(5, 3.4e25);
    large.Write();

    // DrawFrame adds a histogram with no positive bins for the log axis.
    TCanvas canvas("limit", "Limit");
    canvas.SetLogy();
    canvas.DrawFrame(0, 1, 10, 1000);
    double x[] = {1, 3, 6, 9}, y[] = {900, 200, 30, 4};
    TGraph scan(4, x, y);
    scan.SetName("scan");
    scan.Draw("P");
    canvas.Write();
    canvas.Close();

    // The literal key and the nested histogram have different data.
    TH1D literal("literal", "Literal slash", 4, 0, 4);
    literal.Fill(1);
    literal.Write("a/b");
    values.mkdir("a")->cd();
    literal.SetTitle("Nested");
    literal.Fill(2);
    literal.Write("b");
    values.cd();

    // ROOT adds a frame and a title when it paints the histogram. The extra text box is a user annotation.
    TCanvas painted("painted", "Painted");
    TH1D signal("signal", "Signal;Time [ns];Counts", 4, 0, 4);
    signal.Fill(1);
    signal.SetStats(false);
    signal.Draw();
    painted.Update();
    painted.Write();
    auto note = new TPaveText(0.15, 0.7, 0.45, 0.8, "NDC");
    note->SetBit(TObject::kCanDelete);  // The canvas owns both boxes. Only the text identifies the annotation.
    note->SetName("title");
    note->AddText("Run 42");
    note->Draw();
    painted.SetName("annotated");
    painted.Write();
    painted.Close();

    // ROOT paints the multigraph title above the two graphs. Each graph has a different title.
    TCanvas scans("scans", "Scans");
    TMultiGraph graphs("graphs", "Two scans;Time [ns];Counts");
    double other[] = {100, 300, 600, 850};
    auto first = new TGraph(4, x, y);
    auto second = new TGraph(4, x, other);
    first->SetNameTitle("A", "Channel A;Time [ns];Counts");
    second->SetNameTitle("B", "Channel B;Time [ns];Counts");
    graphs.Add(first);
    graphs.Add(second);
    graphs.Draw("AP");
    scans.Update();
    scans.Write();
    scans.Close();

    // Put 100 entries at each integer from 0 to 60.
    TTree counts("counts", "Counts");
    int n;
    counts.Branch("n", &n);
    for (int i = 0; i < 6100; ++i) {
        n = i % 61;
        counts.Fill();
    }
    counts.Write();
    values.Close();
}
