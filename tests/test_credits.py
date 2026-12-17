import re
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def test_credits_page_matches_system_thanks() -> None:
    source = (ROOT / "common" / "src" / "credits.rs").read_text(encoding="utf-8")
    names = re.findall(r'name_en:\s*"([^"]+)"', source)
    roles = re.findall(r'role_en:\s*"([^"]+)"', source)
    assert names
    assert len(names) == len(roles)
    page = (ROOT / "CREDITS.md").read_text(encoding="utf-8")
    for name, role in zip(names, roles):
        assert name in page
        assert role in page
