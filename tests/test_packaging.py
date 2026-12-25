from pathlib import Path

from scripts.config import APPS_DIR, ProjectConfig, USER_PROGRAMS
from scripts.mkfat_image import demo_files
from scripts.packager import _deploy_program


def test_demo_files_include_every_user_program(tmp_path: Path) -> None:
    config = ProjectConfig(root_dir=tmp_path)
    target = tmp_path / "target"
    target.mkdir()
    expected = {}
    for name, attribute in USER_PROGRAMS:
        program = getattr(config, attribute)
        program.write_bytes(name.encode("ascii"))
        expected[name] = program.read_bytes()

    files = dict(demo_files(config))

    for name, data in expected.items():
        assert files[f"{APPS_DIR}/{name}"] == data


def test_release_files_skip_test_fixtures(tmp_path: Path) -> None:
    config = ProjectConfig(root_dir=tmp_path)
    target = tmp_path / "target"
    target.mkdir()
    for _, attribute in USER_PROGRAMS:
        getattr(config, attribute).write_bytes(b"PROGRAM")

    test_files = dict(demo_files(config))
    release_files = dict(demo_files(config, test_files=False))

    assert "BIGLOG.TXT" in test_files
    assert "FRAGMENTED.BIN" in test_files
    assert "BIGLOG.TXT" not in release_files
    assert "FRAGMENTED.BIN" not in release_files
    assert "BINARY.BIN" in release_files
    assert f"{APPS_DIR}/CHAT.MXE" in release_files


def test_deploy_program_copies_and_verifies(tmp_path: Path) -> None:
    source = tmp_path / "hello.elf"
    source.write_bytes(b"HELLO")
    destination = tmp_path / "usb" / "hello.elf"
    destination.parent.mkdir()

    assert _deploy_program(source, destination) is True
    assert destination.read_bytes() == b"HELLO"


def test_deploy_program_skips_missing_source(tmp_path: Path) -> None:
    destination = tmp_path / "usb" / "hello.elf"
    destination.parent.mkdir()

    assert _deploy_program(tmp_path / "missing.elf", destination) is True
    assert not destination.exists()
