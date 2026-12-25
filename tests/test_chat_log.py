from tests.rust_unit import ROOT, run_rust_unit_tests

SOURCE = ROOT / "common" / "src" / "chat_log.rs"


def test_chat_log_unit_tests() -> None:
    run_rust_unit_tests(SOURCE, "chat_log_tests")
