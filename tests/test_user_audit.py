from tests.rust_unit import ROOT, run_rust_unit_tests

SOURCE = ROOT / "src" / "kernel" / "user" / "audit.rs"


def test_user_audit_unit_tests() -> None:
    run_rust_unit_tests(SOURCE, "user_audit_tests")
