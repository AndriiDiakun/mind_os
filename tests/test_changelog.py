import re
from pathlib import Path

from tests.rust_unit import ROOT

CHANGELOG = ROOT / "CHANGELOG.md"
FEATURES = ROOT / "FEATURES.md"
CARGO = ROOT / "Cargo.toml"

VERSION_HEADING = re.compile(r"(?m)^## (\d+\.\d+\.\d+)\b")
ANY_HEADING = re.compile(r"(?m)^## .+$")
DATE = re.compile(r"\b\d{4}-\d{2}-\d{2}\b")
BULLET = re.compile(r"(?m)^- ")
BANNED_PHRASES = re.compile(r"\b(?:instead of|no longer|used to|fixed)\b", re.IGNORECASE)
TECHNICAL_MARKERS = re.compile(
    r"tokens per second|tokens/s|tok/s|\bAVX2?\b|\bFMA\b|grouped-KV|\bsoftmax\b|"
    r"\btokenizers?\b|\btensors?\b|\bQ[458]_\w+|16-bit cache|5-bit kernel|2 MB pages|"
    r"live check|measurement campaign|Core i5|Q505U|Ryzen|MacBook|"
    r"379 MiB|4\.68 GB|4\.36 GiB|807\.7 MB|1\.06 GB|3\.34 GB|4\.9 GB|2\.5 GB|9\.05 GB|397 MB",
    re.IGNORECASE,
)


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


def changelog_sections() -> list[tuple[str, str]]:
    text = CHANGELOG.read_text(encoding="utf-8")
    sections = []
    for chunk in re.split(r"(?m)^## ", text)[1:]:
        lines = chunk.splitlines()
        sections.append((lines[0], "\n".join(lines[1:])))
    return sections


def test_changelog_has_one_to_five_bullets_per_version() -> None:
    for heading, body in changelog_sections():
        count = len(BULLET.findall(body))
        assert 1 <= count <= 5, f"{heading}: {count} bullets"


def test_changelog_avoids_negative_or_fix_phrasing() -> None:
    for line_no, line in enumerate(CHANGELOG.read_text(encoding="utf-8").splitlines(), 1):
        match = BANNED_PHRASES.search(line)
        assert match is None, f"CHANGELOG.md:{line_no}: {match.group(0)}"


def test_features_and_changelog_stay_plain_language() -> None:
    for path in (FEATURES, CHANGELOG):
        for line_no, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
            match = TECHNICAL_MARKERS.search(line)
            assert match is None, f"{path.name}:{line_no}: {match.group(0)}"


def test_features_describe_what_is_next() -> None:
    assert "What's next" in FEATURES.read_text(encoding="utf-8")
