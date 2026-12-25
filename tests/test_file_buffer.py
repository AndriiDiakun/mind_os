from pathlib import Path

from tests.rust_unit import ROOT, run_rust_unit_tests

SOURCE = ROOT / "src" / "kernel" / "user" / "file_buffer.rs"


def test_file_buffer_unit_tests() -> None:
    run_rust_unit_tests(SOURCE, "file_buffer_tests")
