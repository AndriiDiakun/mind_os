from pathlib import Path
from scripts.config import ProjectConfig
from scripts.runner import prepare_esp_disk


def test_config_paths(tmp_path: Path) -> None:
    config = ProjectConfig(root_dir=tmp_path)
    assert config.target_dir == tmp_path / "target" / "x86_64-unknown-uefi"
    assert config.esp_dir == tmp_path / "target" / "esp"
    assert config.boot_dir == tmp_path / "target" / "esp" / "EFI" / "BOOT"
    assert config.boot_efi_file == tmp_path / "target" / "esp" / "EFI" / "BOOT" / "BOOTX64.EFI"
    assert config.efi_binary(release=True) == tmp_path / "target" / "x86_64-unknown-uefi" / "release" / "mind_os.efi"
    assert config.efi_binary(release=False) == tmp_path / "target" / "x86_64-unknown-uefi" / "debug" / "mind_os.efi"


def test_prepare_esp_disk(tmp_path: Path) -> None:
    config = ProjectConfig(root_dir=tmp_path)
    release_dir = config.target_dir / "release"
    release_dir.mkdir(parents=True, exist_ok=True)
    fake_efi = release_dir / "mind_os.efi"
    fake_efi.write_bytes(b"TEST_EFI_DATA")

    success = prepare_esp_disk(config, release=True)
    assert success is True
    assert config.boot_efi_file.is_file()
    assert config.boot_efi_file.read_bytes() == b"TEST_EFI_DATA"


def test_prepare_esp_disk_missing_binary(tmp_path: Path) -> None:
    config = ProjectConfig(root_dir=tmp_path)
    success = prepare_esp_disk(config, release=True)
    assert success is False
