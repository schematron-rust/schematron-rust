"""The Rust toolchain that this repository pins, for the scripts beside this file."""

import os
from pathlib import Path
import shutil
import subprocess

repository = Path(__file__).resolve().parents[1]


def environment(**variables: str) -> dict[str, str]:
    """This process's environment, with the pinned toolchain first on PATH.

    Another `cargo`, such as Homebrew's, may come before rustup's. It ignores
    rust-toolchain.toml and lacks the components and targets that these scripts
    need. Without rustup, whatever `cargo` is on PATH is used.

    A caching compiler wrapper (sccache, kache, ...) is turned off: it can remap
    source paths, which hides tests/ from llvm-cov's default filter and counts
    test helpers as uncovered library code.
    """
    path = os.environ["PATH"]
    if shutil.which("rustup"):
        cargo = subprocess.check_output(["rustup", "which", "cargo"], cwd=repository, text=True)
        path = os.pathsep.join([str(Path(cargo.strip()).parent), path])
    return {**os.environ, "RUSTC_WRAPPER": "", "PATH": path, **variables}
