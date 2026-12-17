import shutil
import subprocess
import time
from scripts.config import ProjectConfig
from scripts.fat_check import check_boot_log, check_image
from scripts.logger import log_error, log_step, log_success, log_warning
from scripts.mkfat_image import build_disk_image, build_image
from scripts.test_model import build as build_test_model

AHCI_MARKER = ("AHCI.TXT", b"Read via the AHCI driver, not ATA PIO.\n")
NVME_MARKER = ("NVME.TXT", b"Read via the NVMe polling driver, drive C.\n")


def prepare_boot_disk(config: ProjectConfig, release: bool = True) -> bool:
    src_efi = config.efi_binary(release=release)
    if not src_efi.is_file():
        log_error(f"File {src_efi} was not found. Build the project first.")
        return False
    log_step("Creating FAT32 boot disk (ESP + test files with long names)")
    try:
        build_image(config.fat_disk_image, config, extra=[("TEST.GGUF", build_test_model())])
        build_disk_image(config.ahci_disk_image, config, extra=[AHCI_MARKER], signature=0x19991025)
        build_disk_image(config.nvme_disk_image, config, extra=[NVME_MARKER], signature=0x19991026)
        log_success(f"FAT32 disk created: {config.fat_disk_image}")
        return True
    except Exception as exc:
        log_error(f"Failed to create FAT32 disk: {exc}")
        return False


def prepare_esp_disk(config: ProjectConfig, release: bool = True) -> bool:
    src_efi = config.efi_binary(release=release)
    if not src_efi.is_file():
        log_error(f"File {src_efi} was not found. Build the project first.")
        return False
    log_step("Preparing virtual ESP partition")
    try:
        config.boot_dir.mkdir(parents=True, exist_ok=True)
        shutil.copy2(src_efi, config.boot_efi_file)

        readme_file = config.esp_dir / "README.TXT"
        if not readme_file.exists():
            readme_file.write_text("Welcome to the Mind OS filesystem!\nDirect ATA PIO and FAT32 sector reads work.\n", encoding="utf-8")

        cfg_file = config.esp_dir / "SYSTEM.CFG"
        if not cfg_file.exists():
            cfg_file.write_text("OS=mind_os\nVERSION=1.0.0\nARCH=x86_64\nMODE=Ring3\nVFS=FAT32\n", encoding="utf-8")

        log_success(f"Image copied to {config.boot_efi_file}")
        return True
    except Exception as exc:
        log_error(f"Failed to prepare ESP disk: {exc}")
        return False


def qemu_command(
    config: ProjectConfig,
    release: bool = True,
    headless: bool = False,
) -> list[str] | None:
    qemu = config.find_qemu()
    if not qemu:
        log_error("QEMU (qemu-system-x86_64) is not installed.")
        return None
    ovmf = config.find_ovmf()
    cmd = [str(qemu), "-m", "256M", "-cpu", "max", "-vga", "std", "-net", "none"]
    if ovmf:
        if not config.fat_disk_image.is_file():
            log_error(f"FAT32 disk {config.fat_disk_image} was not found. Prepare the disk first.")
            return None
        cmd.extend([
            "-bios", str(ovmf),
            "-drive", f"format=raw,file={config.fat_disk_image.as_posix()}",
            "-device", "ich9-ahci,id=ahci0",
            "-drive", f"format=raw,file={config.ahci_disk_image.as_posix()},if=none,id=hdahci",
            "-device", "ide-hd,drive=hdahci,bus=ahci0.0",
            "-device", "nvme,id=nvme0,serial=MINDOSNVME",
            "-drive", f"format=raw,file={config.nvme_disk_image.as_posix()},if=none,id=hdnvme",
            "-device", "nvme-ns,drive=hdnvme,bus=nvme0",
        ])
    else:
        log_warning("OVMF.fd was not found; trying a direct -drive boot.")
        cmd.extend(["-drive", f"format=raw,file={config.efi_binary(release=release)}"])
    if headless:
        cmd.extend(["-display", "none"])
    return cmd


def stop_qemu(proc: subprocess.Popen) -> None:
    if proc.poll() is not None:
        return
    proc.terminate()
    try:
        proc.wait(timeout=2)
    except subprocess.TimeoutExpired:
        proc.kill()


def launch_qemu(
    config: ProjectConfig,
    release: bool = True,
    headless: bool = False,
    timeout_sec: int | None = None,
) -> bool:
    cmd = qemu_command(config, release=release, headless=headless)
    if cmd is None:
        return False
    log_step("Starting QEMU virtual machine")
    try:
        if timeout_sec is None:
            return subprocess.run(cmd, check=False).returncode == 0
        proc = subprocess.Popen(cmd)
        try:
            deadline = time.monotonic() + timeout_sec
            while time.monotonic() < deadline:
                time.sleep(0.25)
                if proc.poll() is not None:
                    log_error(f"QEMU exited unexpectedly with code {proc.returncode}.")
                    return False
            log_success(f"System booted and ran for {timeout_sec} seconds.")
            return True
        finally:
            stop_qemu(proc)
    except Exception as exc:
        log_error(f"Failed to run QEMU: {exc}")
        return False


def wait_for_boot_log(config: ProjectConfig, proc: subprocess.Popen, timeout_sec: int) -> bool:
    deadline = time.monotonic() + timeout_sec
    while time.monotonic() < deadline:
        if proc.poll() is not None:
            log_error(f"QEMU exited unexpectedly with code {proc.returncode}.")
            return False
        if not check_boot_log(config.fat_disk_image.read_bytes()):
            time.sleep(0.3)
            return True
        time.sleep(0.5)
    log_error(f"BOOT.LOG did not appear on the boot volume within {timeout_sec} seconds.")
    return False


def run_system_test(config: ProjectConfig, timeout_sec: int = 120) -> bool:
    log_step("Running automated Bare Metal OS boot test")
    if not prepare_boot_disk(config, release=True):
        return False
    cmd = qemu_command(config, release=True, headless=True)
    if cmd is None:
        return False
    log_step("Starting QEMU virtual machine")
    proc = subprocess.Popen(cmd)
    try:
        if not wait_for_boot_log(config, proc, timeout_sec):
            return False
    finally:
        stop_qemu(proc)
    log_success("System booted and wrote BOOT.LOG.")
    problems = check_image(config.fat_disk_image.read_bytes())
    if problems:
        for problem in problems[:10]:
            log_error(f"FAT: {problem}")
        if len(problems) > 10:
            log_error(f"FAT: {len(problems) - 10} more problem(s)")
        return False
    log_success("FAT chains are intact after boot.")
    return True
