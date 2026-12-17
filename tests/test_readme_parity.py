from __future__ import annotations

import re
from pathlib import Path
from urllib.parse import unquote

import pytest

ROOT = Path(__file__).resolve().parent.parent
LOCAL_README = ROOT / "README.md"
UK_README = ROOT / "README.uk.md"

SECTION = re.compile(r"^## (?!#)(.+)$", re.MULTILINE)
MARKDOWN_LINK = re.compile(r"!?\[[^\]]*\]\(([^)\s]+)\)")
HTML_IMAGE = re.compile(r'<img\s+[^>]*src="([^"]+)"')
LANGUAGE_SWITCH = frozenset({"README.md", "README.uk.md"})


def readme_pair() -> tuple[str, str]:
    return (
        LOCAL_README.read_text(encoding="utf-8"),
        UK_README.read_text(encoding="utf-8"),
    )


def sections(text: str) -> list[str]:
    return SECTION.findall(text)


def markdown_targets(text: str) -> list[str]:
    return MARKDOWN_LINK.findall(text)


def html_images(text: str) -> list[str]:
    return HTML_IMAGE.findall(text)


def normalised_targets(text: str) -> set[str]:
    return {
        "<language-switch>" if target in LANGUAGE_SWITCH else target
        for target in markdown_targets(text)
        if not target.startswith("#")
    }


def test_both_readmes_exist() -> None:
    assert LOCAL_README.is_file()
    assert UK_README.is_file()


def test_same_number_of_sections() -> None:
    english, ukrainian = readme_pair()
    assert len(sections(english)) == len(sections(ukrainian))


def test_same_markdown_targets_in_same_order() -> None:
    english, ukrainian = readme_pair()

    def sequence(text: str) -> list[str]:
        return [
            "<language-switch>" if target in LANGUAGE_SWITCH else target
            for target in markdown_targets(text)
        ]

    assert sequence(english) == sequence(ukrainian)


def test_same_html_images_in_same_order() -> None:
    english, ukrainian = readme_pair()
    assert html_images(english) == html_images(ukrainian)


def test_same_link_targets() -> None:
    english, ukrainian = readme_pair()
    assert normalised_targets(english) == normalised_targets(ukrainian)


@pytest.mark.parametrize("readme", [LOCAL_README, UK_README], ids=["en", "uk"])
def test_local_targets_resolve(readme: Path) -> None:
    text = readme.read_text(encoding="utf-8")
    targets = markdown_targets(text) + html_images(text)
    missing = sorted(
        {target for target in targets if is_missing_local_target(target)}
    )
    assert missing == []


def is_missing_local_target(target: str) -> bool:
    if target.startswith(("http://", "https://", "mailto:", "#", "..")):
        return False
    return not (ROOT / unquote(target)).exists()
