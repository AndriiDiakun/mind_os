from pathlib import Path

from tests.rust_unit import ROOT, run_rust_unit_tests

SOURCE = ROOT / "src" / "kernel" / "image.rs"


def test_image_unit_tests() -> None:
    run_rust_unit_tests(SOURCE, "image_tests")
