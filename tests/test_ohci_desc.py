from pathlib import Path

from tests.rust_unit import ROOT, run_rust_unit_tests

SOURCE = ROOT / "src" / "kernel" / "drivers" / "usb" / "ohci_desc.rs"


def test_ohci_desc_unit_tests() -> None:
    run_rust_unit_tests(SOURCE, "ohci_desc_tests")
