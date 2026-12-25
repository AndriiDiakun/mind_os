import os
import shutil
import subprocess
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[1]
TIMEOUT_SECONDS = 60


def rustc_path() -> str | None:
    found = shutil.which("rustc")
    if found:
        return found
    candidate = Path.home() / ".cargo" / "bin" / ("rustc.exe" if os.name == "nt" else "rustc")
    if candidate.is_file():
        return str(candidate)
    return None


def run_rust_unit_tests(source: Path, name: str) -> None:
    rustc = rustc_path()
    if not rustc:
        pytest.skip("rustc not available")
    output = ROOT / "target" / (f"{name}.exe" if os.name == "nt" else name)
    compile_result = subprocess.run(
        [rustc, "--edition", "2021", "--test", str(source), "-o", str(output)],
        cwd=ROOT,
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
    )
    assert compile_result.returncode == 0, compile_result.stderr
    try:
        run_result = subprocess.run(
            [str(output)],
            cwd=ROOT,
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            timeout=TIMEOUT_SECONDS,
        )
    except subprocess.TimeoutExpired:
        pytest.fail(f"Rust unit tests timed out after {TIMEOUT_SECONDS} s: {name}")
    assert run_result.returncode == 0, run_result.stdout + run_result.stderr
