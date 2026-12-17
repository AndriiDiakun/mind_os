import re
from pathlib import Path

from tests.rust_unit import ROOT

CHANGELOG = ROOT / "CHANGELOG.md"
FEATURES = ROOT / "FEATURES.md"
CARGO = ROOT / "Cargo.toml"
SYNC = ROOT / "scripts" / "sync.py"

VERSION_HEADING = re.compile(r"(?m)^## (\d+\.\d+\.\d+)\b")
ANY_HEADING = re.compile(r"(?m)^## .+$")
DATE = re.compile(r"\b\d{4}-\d{2}-\d{2}\b")


def changelog_versions() -> list[str]:
    return VERSION_HEADING.findall(CHANGELOG.read_text(encoding="utf-8"))


def manifest_version() -> str:
    text = CARGO.read_text(encoding="utf-8")
    return re.search(r'(?m)^version = "([^"]+)"', text).group(1)


def test_newest_changelog_version_matches_manifest() -> None:
    versions = changelog_versions()
    assert versions, "CHANGELOG.md has no version headings"
    assert versions[0] == manifest_version()


def test_changelog_versions_go_down() -> None:
    versions = [tuple(int(part) for part in value.split(".")) for value in changelog_versions()]
    assert versions == sorted(versions, reverse=True), versions


def test_changelog_headings_have_no_dates() -> None:
    for heading in ANY_HEADING.findall(CHANGELOG.read_text(encoding="utf-8")):
        assert not DATE.search(heading), heading


def test_features_describe_what_is_next() -> None:
    assert "What's next" in FEATURES.read_text(encoding="utf-8")


def test_public_sync_publishes_user_documents() -> None:
    text = SYNC.read_text(encoding="utf-8")
    assert '"CHANGELOG.md"' in text
    assert '"FEATURES.md"' in text
