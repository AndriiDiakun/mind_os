import re
from pathlib import Path

from tests.rust_unit import ROOT, run_rust_unit_tests

SOURCE = ROOT / "src" / "kernel" / "user" / "abi.rs"
USER_LIB = ROOT / "user" / "src" / "lib.rs"
CAP_SOURCE = ROOT / "src" / "kernel" / "user" / "cap.rs"

PATTERN = re.compile(r"pub const (SYS_[A-Z_]+|INFO_[A-Z_]+): u64 = ([0-9]+);")
CAP_PATTERN = re.compile(r"pub const (CAP_[A-Z_]+): u64 = ([0-9]+);")


def constants(path: Path, pattern: re.Pattern[str] = PATTERN) -> dict[str, int]:
    return {
        name: int(value)
        for name, value in pattern.findall(path.read_text(encoding="utf-8"))
    }


def test_user_abi_unit_tests() -> None:
    run_rust_unit_tests(SOURCE, "user_abi_tests")


def test_kernel_and_user_capabilities_match() -> None:
    kernel = constants(CAP_SOURCE, CAP_PATTERN)
    user = constants(USER_LIB, CAP_PATTERN)
    assert kernel, "kernel capability constants not found"
    assert user, "user capability constants not found"
    assert kernel == user


def test_kernel_and_user_abi_match() -> None:
    kernel = constants(SOURCE)
    user = constants(USER_LIB)
    assert kernel, "kernel ABI constants not found"
    assert user, "user ABI constants not found"
    assert kernel == user
