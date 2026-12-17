from pathlib import Path

from tests.rust_unit import ROOT, run_rust_unit_tests

SOURCE = ROOT / "src" / "kernel" / "drivers" / "pci_caps.rs"


def test_pci_caps_unit_tests() -> None:
    run_rust_unit_tests(SOURCE, "pci_caps_tests")
