from __future__ import annotations

import re
import struct
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[1]
SMOKE_PATTERN = "target/**/smoke.elf"
FAULT_PATTERN = "target/**/fault.elf"
HELLO_PATTERN = "target/**/hello.elf"
SESSION_PATTERN = "target/**/session.elf"
INIT_PATTERN = "target/**/init.elf"
SHELL_PATTERN = "target/**/shell.elf"
RUST_PROGRAMS = [HELLO_PATTERN, SESSION_PATTERN, INIT_PATTERN, SHELL_PATTERN]

PT_LOAD = 1
PT_DYNAMIC = 2
PF_X = 1
PF_W = 2
ET_DYN = 3
EM_X86_64 = 62
R_X86_64_RELATIVE = 8
DT_NULL = 0
DT_RELA = 7
DT_RELASZ = 8
DT_RELAENT = 9
UD2 = b"\x0f\x0b"


def image_from(pattern: str) -> bytes:
    candidates = sorted(ROOT.glob(pattern), key=lambda path: path.stat().st_mtime)
    if not candidates:
        pytest.skip(f"{Path(pattern).name} has not been generated yet")
    return candidates[-1].read_bytes()


def generated_image() -> bytes:
    return image_from(SMOKE_PATTERN)


def fault_image() -> bytes:
    return image_from(FAULT_PATTERN)


def program_headers(image: bytes) -> list[dict[str, int]]:
    phoff = struct.unpack_from("<Q", image, 32)[0]
    phentsize = struct.unpack_from("<H", image, 54)[0]
    phnum = struct.unpack_from("<H", image, 56)[0]
    headers = []
    for index in range(phnum):
        base = phoff + index * phentsize
        kind, flags, offset, vaddr, _, filesz, memsz, align = struct.unpack_from(
            "<IIQQQQQQ", image, base
        )
        headers.append(
            {
                "kind": kind,
                "flags": flags,
                "offset": offset,
                "vaddr": vaddr,
                "filesz": filesz,
                "memsz": memsz,
                "align": align,
            }
        )
    return headers


def test_header_matches_the_x86_64_pie_contract() -> None:
    image = generated_image()
    assert image[0:4] == b"\x7fELF"
    assert image[4] == 2
    assert image[5] == 1
    assert image[6] == 1
    assert struct.unpack_from("<H", image, 16)[0] == ET_DYN
    assert struct.unpack_from("<H", image, 18)[0] == EM_X86_64
    assert struct.unpack_from("<H", image, 52)[0] == 64
    assert struct.unpack_from("<H", image, 54)[0] == 56


def test_load_segments_are_bounded_and_congruent() -> None:
    image = generated_image()
    loads = [header for header in program_headers(image) if header["kind"] == PT_LOAD]
    assert loads
    for header in loads:
        assert header["filesz"] <= header["memsz"]
        assert header["offset"] + header["filesz"] <= len(image)
        if header["align"] > 1:
            assert header["align"] & (header["align"] - 1) == 0
            assert header["vaddr"] % header["align"] == header["offset"] % header["align"]


def test_no_segment_is_writable_and_executable() -> None:
    image = generated_image()
    for header in program_headers(image):
        if header["kind"] == PT_LOAD:
            assert not (header["flags"] & PF_W and header["flags"] & PF_X)


def test_bss_is_declared_after_the_file_bytes() -> None:
    image = generated_image()
    loads = [header for header in program_headers(image) if header["kind"] == PT_LOAD]
    assert any(header["memsz"] > header["filesz"] for header in loads)


def test_smoke_program_uses_the_syscall_instruction() -> None:
    image = generated_image()
    executable = next(
        header
        for header in program_headers(image)
        if header["kind"] == PT_LOAD and header["flags"] & PF_X
    )
    code = image[executable["offset"] : executable["offset"] + executable["filesz"]]
    assert b"\x0f\x05" in code
    assert b"\xcd\x80" not in code


def test_entry_point_falls_inside_an_executable_segment() -> None:
    image = generated_image()
    entry = struct.unpack_from("<Q", image, 24)[0]
    executable = [
        header
        for header in program_headers(image)
        if header["kind"] == PT_LOAD and header["flags"] & PF_X
    ]
    assert any(
        header["vaddr"] <= entry < header["vaddr"] + header["memsz"]
        for header in executable
    )


def test_dynamic_table_describes_one_relative_relocation() -> None:
    image = generated_image()
    dynamic = next(
        header for header in program_headers(image) if header["kind"] == PT_DYNAMIC
    )
    tags = {}
    for offset in range(0, dynamic["filesz"], 16):
        tag, value = struct.unpack_from("<qQ", image, dynamic["offset"] + offset)
        if tag == DT_NULL:
            break
        tags[tag] = value
    assert tags[DT_RELAENT] == 24
    assert tags[DT_RELASZ] == 24
    rela = tags[DT_RELA]
    r_offset, r_info, r_addend = struct.unpack_from("<QQq", image, rela)
    assert r_info & 0xFFFFFFFF == R_X86_64_RELATIVE
    assert r_info >> 32 == 0
    loads = [header for header in program_headers(image) if header["kind"] == PT_LOAD]
    assert any(
        header["vaddr"] <= r_offset < header["vaddr"] + header["memsz"]
        for header in loads
    )
    assert any(
        header["vaddr"] <= r_addend < header["vaddr"] + header["memsz"]
        for header in loads
    )


def test_fault_probe_is_a_minimal_executable_pie() -> None:
    image = fault_image()
    assert image[0:4] == b"\x7fELF"
    assert image[4] == 2
    assert image[5] == 1
    assert image[6] == 1
    assert struct.unpack_from("<H", image, 16)[0] == ET_DYN
    assert struct.unpack_from("<H", image, 18)[0] == EM_X86_64
    loads = [header for header in program_headers(image) if header["kind"] == PT_LOAD]
    assert len(loads) == 1
    header = loads[0]
    assert header["flags"] & PF_X
    assert not header["flags"] & PF_W
    assert header["filesz"] <= header["memsz"]
    assert header["offset"] + header["filesz"] <= len(image)


def test_fault_probe_entry_points_at_ud2() -> None:
    image = fault_image()
    entry = struct.unpack_from("<Q", image, 24)[0]
    loads = [header for header in program_headers(image) if header["kind"] == PT_LOAD]
    header = loads[0]
    assert header["vaddr"] <= entry < header["vaddr"] + header["memsz"]
    file_offset = header["offset"] + (entry - header["vaddr"])
    assert image[file_offset : file_offset + len(UD2)] == UD2


@pytest.mark.parametrize("pattern", RUST_PROGRAMS)
def test_rust_program_is_a_page_aligned_pie(pattern: str) -> None:
    image = image_from(pattern)
    assert image[0:4] == b"\x7fELF"
    assert image[4] == 2
    assert image[5] == 1
    assert image[6] == 1
    assert struct.unpack_from("<H", image, 16)[0] == ET_DYN
    assert struct.unpack_from("<H", image, 18)[0] == EM_X86_64
    loads = [header for header in program_headers(image) if header["kind"] == PT_LOAD]
    assert loads
    for header in loads:
        assert header["filesz"] <= header["memsz"]
        assert header["offset"] + header["filesz"] <= len(image)
        if header["filesz"] > 0:
            assert header["vaddr"] % 0x1000 == 0
            assert header["offset"] % 0x1000 == 0
        else:
            assert header["align"] > 1
            assert header["vaddr"] % header["align"] == header["offset"] % header["align"]
        assert not (header["flags"] & PF_W and header["flags"] & PF_X)


@pytest.mark.parametrize("pattern", RUST_PROGRAMS)
def test_rust_program_entry_falls_inside_an_executable_segment(pattern: str) -> None:
    image = image_from(pattern)
    entry = struct.unpack_from("<Q", image, 24)[0]
    executable = [
        header
        for header in program_headers(image)
        if header["kind"] == PT_LOAD and header["flags"] & PF_X
    ]
    assert any(
        header["vaddr"] <= entry < header["vaddr"] + header["memsz"]
        for header in executable
    )


@pytest.mark.parametrize("pattern", RUST_PROGRAMS)
def test_rust_program_uses_the_syscall_instruction(pattern: str) -> None:
    image = image_from(pattern)
    executable = next(
        header
        for header in program_headers(image)
        if header["kind"] == PT_LOAD and header["flags"] & PF_X
    )
    code = image[executable["offset"] : executable["offset"] + executable["filesz"]]
    assert b"\x0f\x05" in code


def test_user_sources_do_not_use_the_legacy_int80() -> None:
    legacy = re.compile(r"int\s+(?:\$)?\s*0x80", re.IGNORECASE)
    sources = list((ROOT / "user" / "src").rglob("*.rs"))
    assert sources, "user sources not found"
    for source in sources:
        assert not legacy.search(source.read_text(encoding="utf-8")), source


@pytest.mark.parametrize("pattern", RUST_PROGRAMS)
def test_rust_program_relocations_are_relative_and_bounded(pattern: str) -> None:
    image = image_from(pattern)
    dynamic = next(
        (header for header in program_headers(image) if header["kind"] == PT_DYNAMIC),
        None,
    )
    if dynamic is None:
        return
    tags = {}
    for offset in range(0, dynamic["filesz"], 16):
        tag, value = struct.unpack_from("<qQ", image, dynamic["offset"] + offset)
        if tag == DT_NULL:
            break
        tags[tag] = value
    size = tags.get(DT_RELASZ, 0)
    if size == 0:
        return
    assert tags[DT_RELAENT] == 24
    assert size % 24 == 0
    rela = tags[DT_RELA]
    loads = [header for header in program_headers(image) if header["kind"] == PT_LOAD]
    for index in range(size // 24):
        r_offset, r_info, r_addend = struct.unpack_from("<QQq", image, rela + index * 24)
        assert r_info & 0xFFFFFFFF == R_X86_64_RELATIVE
        assert r_info >> 32 == 0
        assert any(
            header["vaddr"] <= r_offset < header["vaddr"] + header["memsz"]
            for header in loads
        )
        assert any(
            header["vaddr"] <= r_addend < header["vaddr"] + header["memsz"]
            for header in loads
        )
