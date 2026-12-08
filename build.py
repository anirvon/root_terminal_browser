"""Set up the ROOT reader and build the release executable on Linux."""

from pathlib import Path
from importlib.util import find_spec
from urllib.request import urlopen
import argparse
import hashlib
import os
import shutil
import subprocess
import sys
import tempfile


# PyPA keeps separate archives for the last releases that support Python 3.8 and 3.9.
VIRTUALENV_SOURCE = "https://raw.githubusercontent.com/pypa/get-virtualenv/9fff07f7e7491c334b1314f3463392bd980c5463/public"
VIRTUALENV_ARCHIVES = {
    (3, 8): ("3.8/virtualenv.pyz", "fa5867a9909c8189cafd2e14ad2357b04f6dba30613ba5107e7ca68bdb48042a"),
    (3, 9): ("3.9/virtualenv.pyz", "e8da0c57cbfad27446e5f7b6c6304d2ca1612bd556a2cec4792881e3db00dbdd"),
}
VIRTUALENV_DEFAULT = ("virtualenv.pyz", "ff261c75a833f81f75eddaba971742645a168b8c0faf520e50f92f209ea3071e")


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


def prepare_environment(environment):
    python = environment / "bin/python"
    if python.is_file() and (environment / "pyvenv.cfg").is_file():
        probe = f"import pip, sys; sys.exit(sys.prefix == sys.base_prefix or sys.version_info[:2] != {sys.version_info[:2]})"
        if subprocess.run([python, "-I", "-c", probe], stderr=subprocess.DEVNULL).returncode == 0:
            return

    if find_spec("venv") and find_spec("ensurepip"):
        subprocess.run([sys.executable, "-m", "venv", environment], check=True)
    elif find_spec("virtualenv"):
        subprocess.run([sys.executable, "-m", "virtualenv", environment], check=True)
    else:
        archive, checksum = VIRTUALENV_ARCHIVES.get(sys.version_info[:2], VIRTUALENV_DEFAULT)
        url = f"{VIRTUALENV_SOURCE}/{archive}"
        print("Downloading PyPA virtualenv to create the project environment.", flush=True)
        try:
            with urlopen(url, timeout=60) as response:
                data = response.read()
        except OSError as error:
            sys.exit(f"Could not download {url}: {error}\nRun build.py with a Python that provides venv and ensurepip, or virtualenv.")
        if hashlib.sha256(data).hexdigest() != checksum:
            sys.exit(f"SHA-256 check failed for {url}.")
        with tempfile.TemporaryDirectory() as temporary:
            bootstrap = Path(temporary) / "virtualenv.pyz"
            bootstrap.write_bytes(data)
            subprocess.run([sys.executable, "-I", bootstrap, "--no-download", environment], check=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    root_options = parser.add_mutually_exclusive_group()
    root_options.add_argument("--with-root", action="store_true", help="Install PyROOT if needed for ROOT canvas export.")
    root_options.add_argument("--without-root", dest="with_root", action="store_false", help="Skip the PyROOT installation (default).")
    parser.set_defaults(with_root=False)
    args = parser.parse_args()
    project = Path(__file__).resolve().parent
    if sys.version_info < (3, 8):
        sys.exit("Run build.py with Python 3.8 or later.")
    if shutil.which("cargo") is None:
        cargo_bin = Path(os.environ.get("CARGO_HOME") or Path.home() / ".cargo") / "bin"
        os.environ["PATH"] = str(cargo_bin) + os.pathsep + os.environ.get("PATH", os.defpath)
        if shutil.which("cargo") is None:
            sys.exit("Install Rust and Cargo for your account, then run build.py again.\n"
                     "  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal")

    environment = environment_directory(project)
    python = environment / "bin/python"
    print(f"Python environment: {environment}", flush=True)
    prepare_environment(environment)
    subprocess.run([python, "-Im", "pip", "install", "-r", "requirements.txt"], cwd=project, check=True)
    if args.with_root:
        if subprocess.run([python, "-c", "import ROOT; ROOT.gROOT.GetVersion()"], stderr=subprocess.DEVNULL).returncode:
            subprocess.run([python, "-Im", "pip", "install", "ROOT"], check=True)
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
