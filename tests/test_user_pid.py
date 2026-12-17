from tests.rust_unit import ROOT, run_rust_unit_tests

SOURCE = ROOT / "src" / "kernel" / "user" / "pid.rs"


def test_user_pid_unit_tests() -> None:
    run_rust_unit_tests(SOURCE, "user_pid_tests")
