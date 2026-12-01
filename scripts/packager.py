import ctypes
import shutil
import string
from pathlib import Path

from scripts.config import ProjectConfig
from scripts.logger import log_error, log_step, log_success
from scripts.mkfat_image import build_disk_image, demo_files

BOOT_EFI_REL = "EFI/BOOT/BOOTX64.EFI"
DRIVE_REMOVABLE = 2

DIST_README = """Mind OS USB distribution
========================

How to boot
-----------
1. Format a USB stick as FAT32 (UEFI reads only FAT).
2. Copy the ENTIRE contents of this folder onto the stick, keeping the
   EFI folder layout exactly as is.
3. Reboot, open the firmware boot menu (usually F12/F11/F8/Esc) and pick
   the USB drive entry marked "UEFI:".

Do not rename BOOTX64.EFI and do not move it out of EFI/BOOT — this exact
path is what UEFI firmware looks up automatically.

Requirements
------------
- A 64-bit x86 PC or Intel Mac with UEFI (CSM/Legacy off, Secure Boot off).
- Any FAT32 USB stick. The OS itself is one file of about a megabyte.
- A PS/2 or USB keyboard; a mouse is optional.
- No internal disk is required: the system runs from the stick.

Files
-----
EFI/BOOT/BOOTX64.EFI      The OS itself (UEFI fallback boot path).
README.TXT                Short greeting, try: cat README.TXT
SYSTEM.CFG                Sample config readable from the OS shell.
BIGLOG.TXT                5000-line log to test the cat pager
                          (SPACE/ENTER - next page, Q - quit).
BINARY.BIN                Binary blob to test binary detection: cat BINARY.BIN
My Long File Name.txt     Long name with spaces: LFN + case-insensitive lookup.
Протокол запуску ядра.txt Cyrillic long name: LFN + font rendering, try:
                          cat протокол запуску ядра.txt

Notes
-----
- Mind OS reads GPT partitions, FAT16/32 and exFAT (read/write), and NTFS (read-only);
  it drives ATA/PIO, AHCI, NVMe and USB mass-storage devices. `drives` numbers every
  partition with its type and filesystem; `drive B 4` mounts the one you choose.
  BitLocker volumes are detected and reported as locked, not unlocked.
- The boot stick itself must be FAT32, because UEFI firmware reads only FAT.
  Sticks larger than 32 GB are formatted as exFAT by Windows; reformat the
  boot stick as FAT32. exFAT and NTFS are supported as data volumes.
- Developer shortcut: `python run.py --usb` rebuilds the OS and copies
  BOOTX64.EFI onto a plugged-in FAT32 stick (auto-detected).

Українська версія
=================

Як завантажити
--------------
1. Відформатуйте флешку у FAT32 (UEFI читає лише FAT).
2. Скопіюйте ВЕСЬ вміст цієї теки на флешку, зберігаючи структуру теки EFI.
3. Перезавантажте ПК, відкрийте меню завантаження прошивки (зазвичай
   F12/F11/F8/Esc) і оберіть запис "UEFI:" із назвою флешки.

Не перейменовуйте BOOTX64.EFI і не виносьте його з теки EFI/BOOT — саме
цей шлях прошивка UEFI шукає автоматично.

Вимоги
------
- 64-бітний x86 ПК або Intel Mac з UEFI (CSM/Legacy вимкнено, Secure Boot вимкнено).
- Будь-яка FAT32-флешка. Сама ОС — один файл розміром близько мегабайта.
- Клавіатура PS/2 або USB; мишка необов'язкова.
- Внутрішній диск не потрібен: система працює з флешки.

Файли
-----
EFI/BOOT/BOOTX64.EFI      Сама ОС (fallback-шлях завантаження UEFI).
README.TXT                Коротке привітання, спробуйте: cat README.TXT
SYSTEM.CFG                Приклад конфігураційного файла для шелла ОС.
BIGLOG.TXT                Лог на 5000 рядків для перевірки пейджера cat
                          (SPACE/ENTER — наступна сторінка, Q — вихід).
BINARY.BIN                Бінарний файл для перевірки детекту бінарного:
                          cat BINARY.BIN
My Long File Name.txt     Довге ім'я з пробілами: LFN і пошук без урахування
                          регістру.
Протокол запуску ядра.txt Кириличне довге ім'я: LFN і рендеринг шрифту,
                          спробуйте: cat протокол запуску ядра.txt

Примітки
--------
- Mind OS читає GPT-розділи, FAT16/32 та exFAT (читання й запис) і NTFS (лише
  читання); бачить диски ATA/PIO, AHCI, NVMe і USB-накопичувачі. `drives` нумерує
  кожен розділ із типом і файловою системою; `drive B 4` монтує вибраний.
  Томи BitLocker розпізнаються й показуються як заблоковані, без розблокування.
- Завантажувальна флешка має бути FAT32, бо прошивка UEFI читає лише FAT.
  Флешки більші за 32 ГБ Windows форматує як exFAT; переформатуйте
  завантажувальну у FAT32. exFAT і NTFS підтримуються як розділи даних.
- Розробникам: `python run.py --usb` перезбирає ОС і копіює BOOTX64.EFI на
  вставлену FAT32-флешку (визначається автоматично).
"""


def package_usb(config: ProjectConfig, release: bool = True) -> bool:
    src_efi = config.efi_binary(release=release)
    if not src_efi.is_file():
        log_error(f"Файл {src_efi} не знайдено. Спочатку виконайте збірку.")
        return False
    log_step("Створення USB-дистрибутиву (dist/USB_drive)")
    try:
        tree = config.usb_tree_dir
        for rel, data in demo_files(config):
            dest = tree.joinpath(*rel.split("/"))
            dest.parent.mkdir(parents=True, exist_ok=True)
            dest.write_bytes(data)
        (tree / "README_DIST.txt").write_text(DIST_README, encoding="utf-8")
        log_success(f"USB-теку створено: {tree}")
        return True
    except Exception as exc:
        log_error(f"Не вдалося створити USB-теку: {exc}")
        return False


def package_usb_image(config: ProjectConfig, release: bool = True) -> bool:
    src_efi = config.efi_binary(release=release)
    if not src_efi.is_file():
        log_error(f"Файл {src_efi} не знайдено. Спочатку виконайте збірку.")
        return False
    log_step("Створення образу USB-диска для Rufus/Etcher (dist/mindos_usb.img)")
    try:
        build_disk_image(config.usb_disk_image, config)
        log_success(f"Образ USB-диска створено: {config.usb_disk_image}")
        return True
    except Exception as exc:
        log_error(f"Не вдалося створити образ USB-диска: {exc}")
        return False


def package_all(config: ProjectConfig, release: bool = True) -> bool:
    return package_usb(config, release=release) and package_usb_image(config, release=release)


def _volume_info(letter: str) -> tuple[bool, str, str]:
    root = f"{letter}:\\"
    fs = ctypes.create_unicode_buffer(64)
    label = ctypes.create_unicode_buffer(261)
    ok = ctypes.windll.kernel32.GetVolumeInformationW(root, label, 261, None, None, None, fs, 64)
    return bool(ok), fs.value, label.value


def _is_deployable(letter: str) -> tuple[bool, str]:
    kind = ctypes.windll.kernel32.GetDriveTypeW(f"{letter}:\\")
    if kind != DRIVE_REMOVABLE:
        return False, f"{letter}: не з'ємний носій (тип {kind})"
    _, fs, _ = _volume_info(letter)
    if fs.upper() != "FAT32":
        return False, f"{letter}: файлова система {fs or '?'} — UEFI читає тільки FAT32"
    return True, ""


def deploy_usb(config: ProjectConfig, letter: str | None = None) -> bool:
    src_efi = config.efi_binary(release=True)
    if not src_efi.is_file():
        log_error(f"Файл {src_efi} не знайдено. Спочатку виконайте збірку (--build).")
        return False

    if letter:
        target = letter.strip().rstrip(":\\/").upper()
        if len(target) != 1 or target not in string.ascii_uppercase:
            log_error(f"Некоректна літера диска: {letter!r}")
            return False
        ok, reason = _is_deployable(target)
        if not ok:
            log_error(reason)
            return False
    else:
        candidates = [l for l in string.ascii_uppercase if _is_deployable(l)[0]]
        if len(candidates) == 1:
            target = candidates[0]
            log_step(f"Флешку знайдено автоматично: {target}:")
        elif len(candidates) == 0:
            log_error(
                "FAT32-флешку не знайдено. Відформатуйте у FAT32 (або запишіть "
                "dist/mindos_usb.img через Rufus/Etcher) і вставте носій."
            )
            return False
        else:
            listing = ", ".join(f"{l}:" for l in candidates)
            log_error(f"Знайдено декілька FAT32-флешок ({listing}) — вкажіть літеру: run.py --usb <літера>")
            return False

    root = f"{target}:\\"
    dest = Path(root) / BOOT_EFI_REL.replace("/", "\\")
    log_step(f"Копіювання {src_efi.name} -> {dest}")
    try:
        dest.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(src_efi, dest)
        if dest.stat().st_size != src_efi.stat().st_size:
            log_error("Копія не збігається за розміром з оригіналом — запис не перевірено.")
            return False
        _, _, label = _volume_info(target)
        size_kb = src_efi.stat().st_size / 1024
        log_success(f"BOOTX64.EFI оновлено на {target}: ({label or 'без мітки'}, {size_kb:.0f} КБ). Для бута більше нічого не потрібно.")
        return True
    except Exception as exc:
        log_error(f"Не вдалося скопіювати EFI на {target}:: {exc}")
        return False
