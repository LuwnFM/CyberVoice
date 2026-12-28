"""Assemble the Windows x64 build toolkit without the NVIDIA GUI installer."""

import hashlib
from pathlib import Path
import shutil
import subprocess
import sys
import zipfile

# Pinned from https://developer.download.nvidia.com/compute/cuda/redist/redistrib_12.9.0.json
BASE = "https://developer.download.nvidia.com/compute/cuda/redist"
PACKAGES = {
    "cuda_cccl": ("12.9.27", "17aaa7c6b8f94a417d8f3261780b7e34b9cbdfab7513bce86768623b06aa28b5"),
    "cuda_cudart": ("12.9.37", "f96afe6df898bc8510c48b44668bd9f825731efbf460f3640a922b2b8ae59ccc"),
    "cuda_nvcc": ("12.9.41", "b83e3d6e57a078ba064051782d6312fbe4a3c8f73d6fe771b768e924a5d95788"),
    "libcublas": ("12.9.0.13", "20d9c2cd3810c948b875820917b38053dacf200b23cb3b8b8a14ff3569aa1f31"),
}
REQUIRED = (
    "bin/nvcc.exe", "bin/ptxas.exe", "nvvm/bin/cicc.exe", "nvvm/libdevice/libdevice.10.bc",
    "include/cuda_runtime.h", "include/cuda/std/array", "include/cublas_v2.h",
    "lib/x64/cudart.lib", "lib/x64/cublas.lib", "lib/x64/cublasLt.lib",
    "bin/cudart64_12.dll", "bin/cublas64_12.dll", "bin/cublasLt64_12.dll",
)


def sha256(path):
    digest = hashlib.sha256()
    with path.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def install(root, cache):
    cache.mkdir(parents=True, exist_ok=True)
    root.mkdir(parents=True, exist_ok=False)
    for name, (version, expected) in PACKAGES.items():
        folder = f"{name}-windows-x86_64-{version}-archive"
        archive = cache / f"{name}.zip"
        print(f"Checking {folder}", flush=True)
        if not archive.is_file() or sha256(archive) != expected:
            url = f"{BASE}/{name}/windows-x86_64/{folder}.zip"
            subprocess.run([
                "curl", "-q", "--fail", "--silent", "--show-error", "--location",
                "--proto", "=https", "--proto-redir", "=https", "--retry", "3",
                "--connect-timeout", "30", "--max-time", "600", "--output", str(archive), url,
            ], check=True)
            if sha256(archive) != expected:
                raise RuntimeError(f"SHA-256 mismatch for {name}")
        with zipfile.ZipFile(archive) as package:
            for entry in package.infolist():
                if entry.is_dir():
                    continue
                relative = Path(entry.filename).relative_to(folder)
                if ".." in relative.parts:
                    raise ValueError(f"Unexpected CUDA archive path: {entry.filename}")
                if relative == Path("LICENSE"):
                    relative = Path("licenses", f"{name}.txt")
                target = root / relative
                target.parent.mkdir(parents=True, exist_ok=True)
                with package.open(entry) as src, target.open("xb") as dst:
                    shutil.copyfileobj(src, dst)
    for path in REQUIRED:
        if not (root / path).is_file():
            raise RuntimeError(f"CUDA toolkit missing {path}")
    print(f"Verified CUDA 12.9 in {root}")


if __name__ == "__main__":
    install(Path(sys.argv[1]), Path(sys.argv[2]))
