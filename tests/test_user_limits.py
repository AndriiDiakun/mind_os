import re
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def constant(source: str, name: str) -> int:
    match = re.search(rf"pub const {name}: \w+ = ([^;]+);", source)
    assert match is not None, name
    return int(eval(match.group(1), {"__builtins__": {}}, {}))


def test_buffered_limits_fit_the_kernel_heap() -> None:
    config = (ROOT / "src" / "kernel" / "user" / "config.rs").read_text(encoding="utf-8")
    memory = (ROOT / "src" / "kernel" / "memory" / "mod.rs").read_text(encoding="utf-8")
    pages = constant(memory, "KERNEL_HEAP_PAGES")
    heap_size = eval(
        re.search(r"pub const KERNEL_HEAP_SIZE: usize = ([^;]+);", memory).group(1),
        {"__builtins__": {}},
        {"KERNEL_HEAP_PAGES": pages},
    )
    program_limit = constant(config, "PROGRAM_SIZE_LIMIT")
    page_limit = constant(config, "PROGRAM_PAGE_LIMIT")
    file_limit = constant(config, "FILE_SIZE_LIMIT")
    open_budget = constant(config, "OPEN_BUFFER_BUDGET")
    assert heap_size == 4 * 1024 * 1024
    assert program_limit <= heap_size // 2
    assert page_limit * 64 <= heap_size // 4
    assert file_limit <= heap_size // 4
    assert open_budget <= heap_size // 8


def test_user_heap_limit_matches_common_constant() -> None:
    config = (ROOT / "src" / "kernel" / "user" / "config.rs").read_text(encoding="utf-8")
    common = (ROOT / "common" / "src" / "lib.rs").read_text(encoding="utf-8")
    assert constant(common, "USER_HEAP_MAX_BYTES") == constant(config, "HEAP_MAX_BYTES")
