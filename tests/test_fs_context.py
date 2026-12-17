from tests.rust_unit import ROOT, run_rust_unit_tests

SOURCE = ROOT / "src" / "kernel" / "fs" / "context.rs"


def test_fs_context_unit_tests() -> None:
    run_rust_unit_tests(SOURCE, "fs_context_tests")
