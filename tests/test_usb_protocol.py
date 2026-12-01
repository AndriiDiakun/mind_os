from pathlib import Path

from tests.rust_unit import ROOT, run_rust_unit_tests

SOURCE = ROOT / "src" / "kernel" / "drivers" / "usb" / "protocol.rs"


def test_usb_protocol_unit_tests() -> None:
    run_rust_unit_tests(SOURCE, "usb_protocol_tests")
