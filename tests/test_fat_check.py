import struct
from pathlib import Path

from scripts.config import ProjectConfig
from scripts.fat_check import Volume, check_boot_log, check_image
from scripts.mkfat_image import build_image


def make_image(tmp_path: Path, efi_size: int = 600 * 1024, extra=()) -> bytes:
    config = ProjectConfig(root_dir=tmp_path)
    release = config.target_dir / "release"
    release.mkdir(parents=True, exist_ok=True)
    payload = bytes((i * 7 + 13) % 256 for i in range(efi_size))
    (release / "mind_os.efi").write_bytes(payload)
    image_path = tmp_path / "fat.img"
    build_image(image_path, config, extra=list(extra))
    return image_path.read_bytes()


def test_fresh_image_is_consistent(tmp_path: Path) -> None:
    image = make_image(tmp_path)
    assert check_image(image) == []


def test_boot_log_is_required(tmp_path: Path) -> None:
    image = make_image(tmp_path)
    assert check_boot_log(image) == ["BOOT.LOG was not written to the boot volume"]


def test_boot_log_is_accepted(tmp_path: Path) -> None:
    image = make_image(tmp_path, extra=[("BOOT.LOG", b"BUILD: mind_os test\n")])
    assert check_image(image) == []
    assert check_boot_log(image) == []


def test_truncated_chain_is_reported(tmp_path: Path) -> None:
    image = bytearray(make_image(tmp_path))
    volume = Volume(bytes(image))
    efi = next(entry for entry in volume.entries if entry.path.endswith("BOOTX64.EFI"))
    assert len(efi.clusters) > 3
    victim = efi.clusters[len(efi.clusters) // 2]
    for copy in range(volume.num_fats):
        offset = volume.fat_start + copy * volume.fat_bytes + victim * 4
        struct.pack_into("<I", image, offset, 0)

    problems = check_image(bytes(image))
    assert any(efi.path in problem and "chain" in problem for problem in problems)
    assert any("not referenced" in problem for problem in problems)
