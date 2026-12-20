"""Create a ROOT file with synthetic detector data for the terminal browser."""

import argparse
from pathlib import Path

import numpy as np
import ROOT


def write_graphs(root):
    energy = np.array([1., 1.7, 2.5, 3.3, 4.2, 5., 6., 7., 8., 9.3, 10.5])
    signal = np.array([12., 21., 32., 43., 52., 60., 71., 81., 88., 93., 98.])
    low = np.linspace(0.15, 0.4, len(energy))
    high = np.linspace(0.3, 0.65, len(energy))
    response = ROOT.TGraphAsymmErrors(len(energy), energy, signal, low, high, 30 * low, 14 * high)
    response.SetNameTitle("response", "Detector response (example data);Energy [GeV];Signal [mV]")
    response.Write()

    root.mkdir("graphs").cd()
    time = np.linspace(0., 40., 41)
    pulse = ROOT.TGraph(len(time), time, 60 * (time / 8)**2 * np.exp(2 - time / 4))
    pulse.SetNameTitle("pulse", "Detector pulse;Time [ns];Signal [mV]")
    pulse.Write()

    voltage = np.linspace(500., 1000., 11)
    gain = (voltage / 600)**4
    scan = ROOT.TGraphErrors(len(voltage), voltage, gain, np.full_like(voltage, 15.), 0.35 + 0.06 * gain)
    scan.SetNameTitle("gain", "Gain scan;Voltage [V];Relative gain")
    scan.Write()

    channels = ROOT.TMultiGraph("channels", "Channel response;Energy [GeV];Signal [mV]")
    for name, scale in [("A", 1.), ("B", 0.85)]:
        graph = ROOT.TGraph(len(energy), energy, scale * signal)
        graph.SetNameTitle(name, f"Channel {name};Energy [GeV];Signal [mV]")
        channels.Add(graph)
        ROOT.SetOwnership(graph, False)  # The multigraph owns its members.
    channels.Write()


def fill(hist, *columns):
    for values in zip(*columns):
        hist.Fill(*values)
    hist.Write()


def write_canvas(root):
    root.cd()
    canvas = ROOT.TCanvas("detector", "Detector overview", 2025, 825)
    canvas.Divide(3, 2)
    # Keep each object alive until ROOT writes the canvas.
    plots = [
        ("spectrum", root.Get("spectra/energy"), "HIST"),
        ("correlation", root.Get("maps/energy"), "COLZ"),
        ("waveform", root.Get("graphs/pulse"), "AP"),
        ("voltage", root.Get("graphs/gain"), "AP"),
        ("calibration", root.Get("response"), "AP"),
        ("comparison", root.Get("graphs/channels"), "AP"),
    ]
    for index, (name, plot, option) in enumerate(plots, 1):
        pad = canvas.cd(index)
        pad.SetName(name)
        if plot.InheritsFrom("TH1"):
            plot.SetStats(False)
        elif plot.InheritsFrom("TGraph"):
            plot.SetMarkerStyle(20)
        if name == "correlation":
            pad.SetRightMargin(0.16)
            plot.SetContour(8)
        elif name == "waveform":
            plot.GetXaxis().SetLimits(-2., 42.)
            plot.SetMinimum(-3.)
        # Requesting the multigraph axis paints the canvas and adds extra frames and titles to the saved pads.
        if name != "comparison":
            plot.GetXaxis().CenterTitle()
            plot.GetXaxis().SetTitleOffset(1.3 * plot.GetXaxis().GetTitleOffset())
        plot.Draw(option)
        if name == "calibration":
            profile = root.Get("profile")
            profile.SetStats(False)
            profile.SetMarkerStyle(24)
            profile.Draw("E1 SAME")
        elif name == "comparison":
            legend = ROOT.TLegend(0.14, 0.70, 0.42, 0.86)
            legend.SetName("legend")
            for graph, style in zip(plot.GetListOfGraphs(), (20, 24)):
                graph.SetMarkerStyle(style)
                legend.AddEntry(graph, f"Channel {graph.GetName()}", "p")
            legend.Draw()
        elif name == "correlation":
            diagonal = ROOT.TLine(1., 1., 9., 9.)
            diagonal.SetLineStyle(2)
            diagonal.Draw()
    canvas.Write()
    canvas.Close()


def write_energy_overlay(root):
    root.cd()
    canvas = ROOT.TCanvas("energy_overlay", "Pion and proton dE/dx (example data)", 1350, 825)
    pions = ROOT.TH1D("pions", "Pion energy loss;dE/dx [MeV/cm];Counts per bin", 50, 0., 5.)
    protons = ROOT.TH1D("protons", "Proton energy loss;dE/dx [MeV/cm];Counts per bin", 50, 0., 5.)
    sigma = 0.45  # MeV/cm
    legend = ROOT.TLegend(0.65, 0.72, 0.88, 0.86)
    legend.SetName("legend")
    for hist, label, mean, peak, option in [(pions, "Pions", 2.95, 300, "HIST"), (protons, "Protons", 2.05, 100, "HIST SAME")]:
        hist.SetDirectory(0)
        hist.SetStats(False)
        # Put the peaks at bin centers. Fill each count separately to keep ROOT's count errors and entry totals.
        for index in range(1, hist.GetNbinsX() + 1):
            x = hist.GetBinCenter(index)
            count = round(peak * np.exp(-0.5 * ((x - mean) / sigma)**2))
            for _ in range(count):
                hist.Fill(x)
        hist.GetXaxis().CenterTitle()
        hist.GetXaxis().SetTitleOffset(1.3 * hist.GetXaxis().GetTitleOffset())
        if hist == protons:
            hist.SetLineStyle(2)
        hist.Draw(option)
        legend.AddEntry(hist, label, "l")
    legend.Draw()
    canvas.Write()
    canvas.Close()


def write_trees(root, rng, energy, measured, time, signal, x, y):
    root.mkdir("trees").cd()
    events = ROOT.TTree("Events", "Detector events")
    timing = ROOT.TNtuple("Timing", "Signal timing", "time_ns:signal_mV")
    energies = ROOT.TNtupleD("Energy", "Energy response", "generated_GeV:measured_GeV")
    for tree in (events, timing, energies):
        tree.SetDirectory(0)

    value = np.zeros(1)
    adc = np.zeros(4, dtype=np.float32)
    count = np.zeros(1, dtype=np.int32)
    hits = np.zeros(6, dtype=np.float32)
    hit_energy = ROOT.std.vector("double")()
    hit_rng = np.random.default_rng(1730)  # Keep the original event data unchanged.
    ROOT.gInterpreter.Declare("struct DemoHit { double x_mm; double y_mm; };")
    position = ROOT.DemoHit()
    trigger = ROOT.std.string()
    events.Branch("energy_GeV", value, "energy_GeV/D")
    events.Branch("adc_mV", adc, "adc_mV[4]/F")
    events.Branch("n_hits", count, "n_hits/I")
    events.Branch("hit_time_ns", hits, "hit_time_ns[n_hits]/F")
    events.Branch("hit_energy_GeV", hit_energy)
    events.Branch("position", position)
    events.Branch("trigger", trigger)
    for i in range(len(energy)):
        value[0] = measured[i]
        adc[:] = signal[i] + rng.normal(0., 2., len(adc))
        count[0] = rng.integers(1, len(hits) + 1)
        hits[:] = rng.normal(time[i], 0.4, len(hits))
        # Divide the measured energy among the hits in this event.
        hit_energy.clear()
        for fraction in hit_rng.dirichlet(np.ones(count[0])):
            hit_energy.push_back(float(value[0] * fraction))
        position.x_mm, position.y_mm = x[i], y[i]
        trigger.assign("high" if signal[i] > 60 else "low")
        events.Fill()
        timing.Fill(time[i], signal[i])
        energies.Fill(energy[i], measured[i])
    events.Write()
    timing.Write()
    energies.Write()


def write_demo(root):
    write_graphs(root)
    rng = np.random.default_rng(1729)
    energy = rng.normal(5., 0.7, 2048)
    measured = energy + rng.normal(0., 0.45, len(energy))
    x = rng.normal(0., 3., len(energy))
    y = 0.45 * x + rng.normal(0., 2., len(energy))
    channel = np.clip(np.floor(x / 2) + 6, 0, 11)
    time = 40 + 2 * (energy - 5) + rng.normal(0., 1., len(energy))
    signal = 12 * measured * np.exp(-0.01 * x**2)

    # Use whole intervals between the default ROOT ticks for each bin. Keep integer channel numbers at bin centers.
    root.mkdir("spectra").cd()
    fill(ROOT.TH1D("energy", "Energy spectrum;Measured energy [GeV];Events per bin", 40, 1, 9), measured)
    fill(ROOT.TH1F("time", "Arrival time;Time [ns];Events per bin", 24, 34, 46), time)
    fill(ROOT.TH1I("channel", "Channel occupancy;Channel number;Events per channel", 12, -0.5, 11.5), channel)
    fill(ROOT.TH1S("signal", "Signal amplitude;Signal [mV];Events per bin", 40, 10, 90), signal)
    fill(ROOT.TH1C("pedestal", "Pedestal noise;Voltage [mV];Samples per bin", 40, -4, 4), rng.normal(0., 1., 512))

    root.mkdir("maps").cd()
    fill(ROOT.TH2D("energy", "Energy response;Generated energy [GeV];Measured energy [GeV];Events per bin", 40, 1, 9, 40, 1, 9), energy, measured)
    fill(ROOT.TH2F("spot", "Beam spot;Horizontal position [mm];Vertical position [mm];Events per bin", 24, -12, 12, 36, -9, 9), x, y)
    fill(ROOT.TH2I("time", "Arrival time;Generated energy [GeV];Time [ns];Events per bin", 30, 2, 8, 24, 34, 46), energy, time)
    fill(ROOT.TH2S("signal", "Signal by position;Horizontal position [mm];Signal [mV];Events per bin", 24, -12, 12, 40, 10, 90), x, signal)
    fill(ROOT.TH2C("occupancy", "Channel occupancy;Channel number;Time [ns];Events per bin", 12, -0.5, 11.5, 24, 34, 46), channel, time)

    write_trees(root, rng, energy, measured, time, signal, x, y)
    root.cd()
    fill(ROOT.TProfile("profile", "Mean signal;Generated energy [GeV];Mean signal [mV]", 20, 1, 9), energy, signal)
    write_canvas(root)
    write_energy_overlay(root)
    root.mkdir("unsupported").cd()
    ROOT.TObjString("All data in this file are synthetic.").Write("note")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", type=Path, help="Path for the new ROOT file")
    output = parser.parse_args().output
    if output.exists():
        parser.error(f"{output} already exists. Select a new file name.")
    ROOT.gROOT.SetBatch(True)
    with ROOT.TFile.Open(f"{output}?reproducible=browser-demo.root", "CREATE") as root:
        write_demo(root)


if __name__ == "__main__":
    main()
