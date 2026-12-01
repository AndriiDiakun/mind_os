from pathlib import Path

from tests.rust_unit import ROOT, run_rust_unit_tests

SOURCE = ROOT / "src" / "kernel" / "drivers" / "i2c" / "pipeline.rs"


def test_i2c_pipeline_unit_tests() -> None:
    run_rust_unit_tests(SOURCE, "i2c_pipeline_tests")
