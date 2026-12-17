import re
from pathlib import Path

from tests.rust_unit import ROOT

SOURCE = ROOT / "src"

TRANSLATION_OWNERS = {
    "src/kernel/memory/paging/map.rs",
    "src/kernel/memory/paging/mod.rs",
    "src/kernel/user/memory.rs",
}

SMAP_BYPASS = re.compile(r"\b(stac|clac)\b")


def rust_sources() -> list[Path]:
    return sorted(SOURCE.rglob("*.rs"))


def test_kernel_never_issues_smap_bypass_instructions() -> None:
    offenders = [
        path.relative_to(ROOT).as_posix()
        for path in rust_sources()
        if SMAP_BYPASS.search(path.read_text(encoding="utf-8"))
    ]
    assert offenders == []


def test_user_translation_is_confined_to_the_copy_layer() -> None:
    users = {
        path.relative_to(ROOT).as_posix()
        for path in rust_sources()
        if "translate_user" in path.read_text(encoding="utf-8")
    }
    assert users == TRANSLATION_OWNERS
