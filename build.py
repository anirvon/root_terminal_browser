"""Set up the ROOT reader and build the release executable on Linux."""

from pathlib import Path
import argparse
import hashlib
import os
import shutil
import subprocess
import sys
import tempfile


def environment_directory(project):
    # WSL exposes Windows drives through DrvFS (9p on WSL2). Importing hundreds
    # of small Python files there can dominate the time to open a ROOT file.
    if shutil.which("findmnt"):
        mount = subprocess.run(["findmnt", "-n", "-o", "FSTYPE,OPTIONS", "-T", str(project)], capture_output=True, text=True)
        if mount.stdout.startswith("drvfs ") or "aname=drvfs" in mount.stdout:
            data = Path(os.environ.get("XDG_DATA_HOME") or Path.home() / ".local/share")
            key = hashlib.sha256(os.fsencode(project)).hexdigest()[:16]
            return data.resolve() / "root-terminal-browser" / f"{key}-py{sys.version_info.major}.{sys.version_info.minor}"
    return project / ".venv"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    root_options = parser.add_mutually_exclusive_group()
    root_options.add_argument("--with-root", action="store_true", help="Install PyROOT if needed for ROOT canvas export.")
    root_options.add_argument("--without-root", dest="with_root", action="store_false", help="Skip the PyROOT installation (default).")
    parser.set_defaults(with_root=False)
    args = parser.parse_args()
    project = Path(__file__).resolve().parent
    if shutil.which("cargo") is None:
        sys.exit("Install Rust and Cargo first. See the build instructions in README.md.")

    environment = environment_directory(project)
    python = environment / "bin/python"
    print(f"Python environment: {environment}", flush=True)
    subprocess.run([sys.executable, "-m", "venv", str(environment)], cwd=project, check=True)
    subprocess.run([python, "-m", "pip", "install", "-r", "requirements.txt"], cwd=project, check=True)
    if args.with_root:
        if subprocess.run([python, "-c", "import ROOT; ROOT.gROOT.GetVersion()"], stderr=subprocess.DEVNULL).returncode:
            subprocess.run([python, "-m", "pip", "install", "ROOT"], check=True)
    subprocess.run(["cargo", "build", "--release", "--locked"], cwd=project, check=True)

    # Publish the environment after the dependencies and executable are ready.
    local = project / ".venv"
    if environment != local:
        try:
            local.symlink_to(environment, target_is_directory=True)
        except FileExistsError:
            pass  # Keep an existing environment and its installed packages.
    with tempfile.TemporaryDirectory(dir=project) as temporary:
        link = Path(temporary) / "environment"
        link.symlink_to(local.name if environment == local else environment, target_is_directory=True)
        link.replace(project / ".root-browser-venv")


if __name__ == "__main__":
    try:
        main()
    except subprocess.CalledProcessError as error:
        sys.exit(error.returncode)
