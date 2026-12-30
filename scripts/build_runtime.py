"""Build the portable Windows CPU runtime from pinned upstream binaries."""
import hashlib
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import urllib.request
import zipfile

scripts = Path(__file__).resolve().parent
dest = scripts.parent / "runtime"
url = "https://www.python.org/ftp/python/3.12.10/python-3.12.10-embed-amd64.zip"

with tempfile.TemporaryDirectory(dir=dest.parent) as tmp:
    archive = Path(tmp) / "python.zip"
    urllib.request.urlretrieve(url, archive)
    if hashlib.sha256(archive.read_bytes()).hexdigest() != "4acbed6dd1c744b0376e3b1cf57ce906f9dc9e95e68824584c8099a63025a3c3":
        raise RuntimeError("Python runtime checksum mismatch")
    target = Path(tmp) / "runtime"
    with zipfile.ZipFile(archive) as z:
        z.extractall(target)
    subprocess.run([sys.executable, "-m", "pip", "install", "--no-compile", "--no-deps",
                    "--only-binary=:all:", "--require-hashes", "--platform", "win_amd64",
                    "--python-version", "3.12", "--target", str(target),
                    "-r", str(scripts / "runtime.txt")], check=True)
    shutil.copyfile(scripts / "profile_worker.py", target / "profile_worker.py")
    if dest.exists():
        raise RuntimeError("Move the previous runtime directory aside first")
    target.rename(dest)
