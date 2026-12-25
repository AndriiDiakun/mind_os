import os
import shutil
from dataclasses import dataclass
from pathlib import Path

USER_PROGRAMS = (
    ("SMOKE.MXE", "user_program"),
    ("FAULT.MXE", "fault_program"),
    ("HELLO.MXE", "hello_program"),
    ("SESSION.MXE", "session_program"),
    ("INIT.MXE", "init_program"),
    ("SHELL.MXE", "shell_program"),
    ("CHAT.MXE", "chat_program"),
)

APPS_DIR = "APPS"


@dataclass(frozen=True)
class ProjectConfig:
    root_dir: Path
    target_triple: str = "x86_64-unknown-uefi"
    esp_dir_name: str = "esp"

    @property
    def target_dir(self) -> Path:
        return self.root_dir / "target" / self.target_triple

    @property
    def esp_dir(self) -> Path:
        return self.root_dir / "target" / self.esp_dir_name

    @property
    def fat_disk_image(self) -> Path:
        return self.root_dir / "target" / "mindos_fat32.img"

    @property
    def user_program(self) -> Path:
        return self.root_dir / "target" / "smoke.elf"

    @property
    def fault_program(self) -> Path:
        return self.root_dir / "target" / "fault.elf"

    @property
    def hello_program(self) -> Path:
        return self.root_dir / "target" / "hello.elf"

    @property
    def session_program(self) -> Path:
        return self.root_dir / "target" / "session.elf"

    @property
    def init_program(self) -> Path:
        return self.root_dir / "target" / "init.elf"

    @property
    def shell_program(self) -> Path:
        return self.root_dir / "target" / "shell.elf"

    @property
    def chat_program(self) -> Path:
        return self.root_dir / "target" / "chat.elf"

    @property
    def ahci_disk_image(self) -> Path:
        return self.root_dir / "target" / "mindos_ahci.img"

    @property
    def nvme_disk_image(self) -> Path:
        return self.root_dir / "target" / "mindos_nvme.img"

    @property
    def dist_dir(self) -> Path:
        return self.root_dir / "dist"

    @property
    def usb_tree_dir(self) -> Path:
        return self.dist_dir / "USB_drive"

    @property
    def usb_disk_image(self) -> Path:
        return self.dist_dir / "mindos_usb.img"

    @property
    def boot_dir(self) -> Path:
        return self.esp_dir / "EFI" / "BOOT"

    @property
    def boot_efi_file(self) -> Path:
        return self.boot_dir / "BOOTX64.EFI"

    def efi_binary(self, release: bool = True) -> Path:
        profile = "release" if release else "debug"
        return self.target_dir / profile / "mind_os.efi"

    def find_cargo(self) -> Path | None:
        return self._find_tool("cargo", [Path.home() / ".cargo" / "bin" / "cargo.exe"])

    def find_rustc(self) -> Path | None:
        return self._find_tool("rustc", [Path.home() / ".cargo" / "bin" / "rustc.exe"])

    def find_rustup(self) -> Path | None:
        return self._find_tool("rustup", [Path.home() / ".cargo" / "bin" / "rustup.exe"])

    def find_qemu(self) -> Path | None:
        env_val = os.environ.get("QEMU_PATH")
        if env_val and Path(env_val).is_file():
            return Path(env_val)
        candidates = [
            Path("C:/dev/software/qemu/qemu-system-x86_64.exe"),
            Path("C:/dev/qemu/qemu-system-x86_64.exe"),
            Path("C:/Program Files/qemu/qemu-system-x86_64.exe"),
            Path("C:/Program Files (x86)/qemu/qemu-system-x86_64.exe"),
        ]
        return self._find_tool("qemu-system-x86_64", candidates)

    def find_ovmf(self) -> Path | None:
        env_val = os.environ.get("OVMF_PATH")
        if env_val and Path(env_val).is_file():
            return Path(env_val)
        qemu = self.find_qemu()
        candidates = []
        if qemu:
            candidates.extend([
                qemu.parent / "OVMF.fd",
                qemu.parent / "share" / "OVMF.fd",
            ])
        candidates.extend([
            Path("C:/dev/software/qemu/OVMF.fd"),
            Path("C:/dev/qemu/OVMF.fd"),
            Path("C:/Program Files/qemu/share/OVMF.fd"),
        ])
        for cand in candidates:
            if cand.is_file():
                return cand
        return None

    def _find_tool(self, name: str, fallback_paths: list[Path]) -> Path | None:
        found = shutil.which(name)
        if found:
            return Path(found)
        for path in fallback_paths:
            if path.is_file():
                return path
        return None


def get_default_config() -> ProjectConfig:
    return ProjectConfig(root_dir=Path(__file__).resolve().parent.parent)
