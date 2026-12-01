import shutil
import subprocess
import time
from scripts.config import ProjectConfig
from scripts.fat_check import check_boot_log, check_image
from scripts.logger import log_error, log_step, log_success, log_warning
from scripts.mkfat_image import build_disk_image, build_image

AHCI_MARKER = ("AHCI.TXT", b"Read via the AHCI driver, not ATA PIO.\n")
NVME_MARKER = ("NVME.TXT", b"Read via the NVMe polling driver, drive C.\n")


def prepare_boot_disk(config: ProjectConfig, release: bool = True) -> bool:
    src_efi = config.efi_binary(release=release)
    if not src_efi.is_file():
        log_error(f"Файл {src_efi} не знайдено. Спочатку виконайте збірку.")
        return False
    log_step("Створення FAT32-диска (ESP + тестові файли з довгими іменами)")
    try:
        build_image(config.fat_disk_image, config)
        build_disk_image(config.ahci_disk_image, config, extra=[AHCI_MARKER], signature=0x19991025)
        build_disk_image(config.nvme_disk_image, config, extra=[NVME_MARKER], signature=0x19991026)
        log_success(f"FAT32-диск створено: {config.fat_disk_image}")
        return True
    except Exception as exc:
        log_error(f"Не вдалося створити FAT32-диск: {exc}")
        return False


def prepare_esp_disk(config: ProjectConfig, release: bool = True) -> bool:
    src_efi = config.efi_binary(release=release)
    if not src_efi.is_file():
        log_error(f"Файл {src_efi} не знайдено. Спочатку виконайте збірку.")
        return False
    log_step("Підготовка віртуального розділу ESP")
    try:
        config.boot_dir.mkdir(parents=True, exist_ok=True)
        shutil.copy2(src_efi, config.boot_efi_file)
        
        readme_file = config.esp_dir / "README.TXT"
        if not readme_file.exists():
            readme_file.write_text("Вітаємо у файловій системі Mind OS!\nПряме читання секторів ATA PIO та FAT32 працює успішно.\n", encoding="utf-8")
        
        cfg_file = config.esp_dir / "SYSTEM.CFG"
        if not cfg_file.exists():
            cfg_file.write_text("OS=mind_os\nVERSION=0.1.0\nARCH=x86_64\nMODE=Ring0\nVFS=FAT32\n", encoding="utf-8")

        log_success(f"Образ скопійовано у {config.boot_efi_file}")
        return True
    except Exception as exc:
        log_error(f"Не вдалося підготувати ESP-диск: {exc}")
        return False


def qemu_command(
    config: ProjectConfig,
    release: bool = True,
    headless: bool = False,
) -> list[str] | None:
    qemu = config.find_qemu()
    if not qemu:
        log_error("QEMU (qemu-system-x86_64) не знайдено в системі.")
        return None
    ovmf = config.find_ovmf()
    cmd = [str(qemu), "-m", "256M", "-vga", "std", "-net", "none"]
    if ovmf:
        if not config.fat_disk_image.is_file():
            log_error(f"FAT32-диск {config.fat_disk_image} не знайдено. Спочатку виконайте підготовку диска.")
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
        log_warning("OVMF.fd не знайдено, спроба прямого запуску через -drive.")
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
    log_step("Запуск віртуальної машини QEMU")
    try:
        if timeout_sec is None:
            return subprocess.run(cmd, check=False).returncode == 0
        proc = subprocess.Popen(cmd)
        try:
            deadline = time.monotonic() + timeout_sec
            while time.monotonic() < deadline:
                time.sleep(0.25)
                if proc.poll() is not None:
                    log_error(f"Процес QEMU аварійно завершився з кодом {proc.returncode}.")
                    return False
            log_success(f"Система успішно стартувала та стабільно працювала {timeout_sec} сек.")
            return True
        finally:
            stop_qemu(proc)
    except Exception as exc:
        log_error(f"Помилка при виконанні QEMU: {exc}")
        return False


def wait_for_boot_log(config: ProjectConfig, proc: subprocess.Popen, timeout_sec: int) -> bool:
    deadline = time.monotonic() + timeout_sec
    while time.monotonic() < deadline:
        if proc.poll() is not None:
            log_error(f"Процес QEMU аварійно завершився з кодом {proc.returncode}.")
            return False
        if not check_boot_log(config.fat_disk_image.read_bytes()):
            time.sleep(0.3)
            return True
        time.sleep(0.5)
    log_error(f"BOOT.LOG не з'явився на завантажувальному томі за {timeout_sec} сек.")
    return False


def run_system_test(config: ProjectConfig, timeout_sec: int = 30) -> bool:
    log_step("Запуск автоматичного бут-тесту Bare Metal OS")
    if not prepare_boot_disk(config, release=True):
        return False
    cmd = qemu_command(config, release=True, headless=True)
    if cmd is None:
        return False
    log_step("Запуск віртуальної машини QEMU")
    proc = subprocess.Popen(cmd)
    try:
        if not wait_for_boot_log(config, proc, timeout_sec):
            return False
    finally:
        stop_qemu(proc)
    log_success("Система успішно стартувала та записала BOOT.LOG.")
    problems = check_image(config.fat_disk_image.read_bytes())
    if problems:
        for problem in problems[:10]:
            log_error(f"FAT: {problem}")
        if len(problems) > 10:
            log_error(f"FAT: ще {len(problems) - 10} проблем(и)")
        return False
    log_success("FAT-ланцюжки цілі після завантаження.")
    return True
