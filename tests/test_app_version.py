import re

from tests.rust_unit import ROOT, run_rust_unit_tests

SOURCE = ROOT / "common" / "src" / "version.rs"
VERSIONS = ROOT / "user" / "src" / "versions.rs"


def test_app_version_unit_tests() -> None:
    run_rust_unit_tests(SOURCE, "version_tests")


def test_app_versions_are_independent_semver_values() -> None:
    text = VERSIONS.read_text(encoding="utf-8")
    matches = dict(re.findall(r'pub const (CHAT|SHELL|INIT|HELLO|SESSION): &str = "([^"]+)";', text))
    assert set(matches) == {"CHAT", "SHELL", "INIT", "HELLO", "SESSION"}
    for name, version in matches.items():
        assert re.fullmatch(r"\d+\.\d+\.\d+", version), f"{name}: {version}"
