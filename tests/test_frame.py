from pathlib import Path

from tests.rust_unit import ROOT, run_rust_unit_tests

SOURCE = ROOT / "src" / "kernel" / "memory" / "frame.rs"


def test_frame_unit_tests() -> None:
    run_rust_unit_tests(SOURCE, "frame_tests")
