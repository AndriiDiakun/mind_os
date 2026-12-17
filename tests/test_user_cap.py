from tests.rust_unit import ROOT, run_rust_unit_tests

SOURCE = ROOT / "src" / "kernel" / "user" / "cap.rs"


def test_user_cap_unit_tests() -> None:
    run_rust_unit_tests(SOURCE, "user_cap_tests")
