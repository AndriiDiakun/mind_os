from pathlib import Path

from tests.rust_unit import ROOT, run_rust_unit_tests

SOURCE = ROOT / "src" / "kernel" / "boot_gfx.rs"


def test_boot_gfx_unit_tests() -> None:
    run_rust_unit_tests(SOURCE, "boot_gfx_tests")
