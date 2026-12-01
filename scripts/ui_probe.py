import argparse
import shutil
import socket
import struct
import subprocess
import time
import zlib
from pathlib import Path

from scripts.config import get_default_config
from scripts.logger import log_error, log_step, log_success

BOOT_WAIT = 18.0
KEY_DELAY = 0.09
ENTER_DELAY = 0.7

KEYMAP = {c: c for c in "abcdefghijklmnopqrstuvwxyz0123456789"}
KEYMAP.update({" ": "spc", ".": "dot", "-": "minus", "=": "equal", ",": "comma", "\n": "ret", '"': "shift-apostrophe", "_": "shift-minus"})
KEYMAP.update({c: f"shift-{c.lower()}" for c in "ABCDEFGHIJKLMNOPQRSTUVWXYZ"})


def free_port() -> int:
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


class HmpMonitor:
    def __init__(self, port: int) -> None:
        self.sock = socket.create_connection(("127.0.0.1", port), timeout=5)
        self.sock.settimeout(1.0)
        deadline = time.monotonic() + 5
        buf = b""
        while time.monotonic() < deadline:
            try:
                buf += self.sock.recv(4096)
            except socket.timeout:
                pass
            if b"(qemu)" in buf:
                return
        raise RuntimeError(f"HMP banner not received: {buf!r}")

    def command(self, cmd: str) -> str:
        self.sock.sendall((cmd + "\n").encode())
        deadline = time.monotonic() + 2.0
        buf = b""
        while time.monotonic() < deadline:
            try:
                chunk = self.sock.recv(4096)
            except socket.timeout:
                break
            if not chunk:
                break
            buf += chunk
            if b"(qemu) " in buf:
                break
        return buf.decode(errors="replace")

    def close(self) -> None:
        self.sock.close()


def send_text(monitor: HmpMonitor, text: str) -> None:
    for ch in text:
        key = KEYMAP.get(ch)
        if key is None:
            raise ValueError(f"no sendkey mapping for {ch!r}")
        monitor.command(f"sendkey {key}")
        time.sleep(KEY_DELAY if ch != "\n" else ENTER_DELAY)


def screendump(monitor: HmpMonitor, ppm_path: Path) -> None:
    monitor.command(f"screendump {ppm_path.as_posix()}")
    deadline = time.monotonic() + 5
    while time.monotonic() < deadline:
        if ppm_path.is_file() and ppm_path.stat().st_size > 0:
            time.sleep(0.2)
            return
        time.sleep(0.1)
    raise RuntimeError(f"screendump did not create {ppm_path}")


def ppm_to_png(ppm_path: Path, png_path: Path) -> None:
    data = ppm_path.read_bytes()
    fields = []
    pos = 0
    while len(fields) < 4:
        while pos < len(data) and data[pos] in b" \t\r\n":
            pos += 1
        if pos < len(data) and data[pos:pos + 1] == b"#":
            while pos < len(data) and data[pos] not in b"\r\n":
                pos += 1
            continue
        start = pos
        while pos < len(data) and data[pos] not in b" \t\r\n":
            pos += 1
        fields.append(data[start:pos])
    pos += 1
    width, height, _ = int(fields[1]), int(fields[2]), int(fields[3])
    raw = data[pos:pos + width * height * 3]
    rows = b"".join(b"\x00" + raw[y * width * 3:(y + 1) * width * 3] for y in range(height))

    def chunk(tag: bytes, payload: bytes) -> bytes:
        return struct.pack(">I", len(payload)) + tag + payload + struct.pack(">I", zlib.crc32(tag + payload))

    ihdr = struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)
    png = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", ihdr) + chunk(b"IDAT", zlib.compress(rows, 9)) + chunk(b"IEND", b"")
    png_path.write_bytes(png)


def main() -> int:
    parser = argparse.ArgumentParser(description="Automated UI verification via QEMU HMP")
    parser.add_argument("--image", type=Path, default=None, help="Disk image to boot (default: regenerated test disk)")
    args = parser.parse_args()
    config = get_default_config()
    qemu = config.find_qemu()
    ovfm = config.find_ovmf()
    if qemu is None or ovfm is None:
        log_error("QEMU або OVMF не знайдено")
        return 1

    shots_dir = config.root_dir / "target" / "ui_probe"
    shots_dir.mkdir(parents=True, exist_ok=True)

    if args.image is not None:
        fat_image = args.image.resolve()
        if not fat_image.is_file():
            log_error(f"Образ не знайдено: {fat_image}")
            return 1
        log_step(f"Верифікація образу: {fat_image.name}")
    else:
        from scripts.runner import prepare_boot_disk

        if not prepare_boot_disk(config):
            log_error("Не вдалося створити FAT32-диск")
            return 1
        fat_image = config.fat_disk_image

    port = free_port()
    qemu_log = shots_dir / "qemu.log"
    log_step(f"Запуск QEMU (HMP порт {port})")
    with qemu_log.open("wb") as log:
        proc = subprocess.Popen(
            [
                str(qemu),
                "-bios", str(ovfm),
                "-drive", f"format=raw,file={fat_image.as_posix()}",
                "-device", "ich9-ahci,id=ahci0",
                "-drive", f"format=raw,file={config.ahci_disk_image.as_posix()},if=none,id=hdahci",
                "-device", "ide-hd,drive=hdahci,bus=ahci0.0",
                "-device", "nvme,id=nvme0,serial=MINDOSNVME",
                "-drive", f"format=raw,file={config.nvme_disk_image.as_posix()},if=none,id=hdnvme",
                "-device", "nvme-ns,drive=hdnvme,bus=nvme0",
                "-vga", "std",
                "-display", "none",
                "-serial", f"file:{(shots_dir / 'serial.log').as_posix()}",
                "-monitor", f"tcp:127.0.0.1:{port},server,nowait",
            ],
            cwd=config.root_dir,
            stdout=log,
            stderr=subprocess.STDOUT,
        )

        try:
            monitor = HmpMonitor(port)
            log_step(f"Очікування завантаження {BOOT_WAIT:.0f} с")
            time.sleep(BOOT_WAIT)
            shot(monitor, shots_dir, 0, "home")

            send_text(monitor, "ls\n")
            time.sleep(1.2)
            shot(monitor, shots_dir, 1, "ls_lfn")

            send_text(monitor, "lang uk\nclear\n")
            time.sleep(0.8)
            shot(monitor, shots_dir, 2, "home_uk")

            send_text(monitor, "pwd\n")
            time.sleep(0.6)
            shot(monitor, shots_dir, 3, "pwd")

            send_text(monitor, "drives\n")
            time.sleep(0.8)
            shot(monitor, shots_dir, 4, "drives")

            send_text(monitor, "clear\ndrive b\ncat ahci.txt\n")
            time.sleep(1.5)
            shot(monitor, shots_dir, 5, "ahci_drive_b")

            send_text(monitor, "clear\ndrive c\ncat nvme.txt\n")
            time.sleep(1.5)
            shot(monitor, shots_dir, 6, "nvme_drive_c")

            send_text(monitor, "cat biglog.txt\n")
            time.sleep(1.8)
            shot(monitor, shots_dir, 7, "cat_pager_page1")

            send_text(monitor, " ")
            time.sleep(0.8)
            shot(monitor, shots_dir, 8, "cat_pager_page2")

            send_text(monitor, "q")
            time.sleep(0.4)

            send_text(monitor, "cat binary.bin\n")
            time.sleep(1.5)
            shot(monitor, shots_dir, 9, "cat_binary")

            send_text(monitor, "clear\ncat my long file name.txt\n")
            time.sleep(1.5)
            shot(monitor, shots_dir, 10, "cat_spaces_lfn")

            send_text(monitor, "clear\nint3\n")
            time.sleep(1.0)
            shot(monitor, shots_dir, 11, "int3_idt")

            send_text(monitor, "clear\n")
            time.sleep(0.6)
            for _ in range(2):
                monitor.command("sendkey up")
                time.sleep(0.5)
            shot(monitor, shots_dir, 12, "history_recall")

            monitor.command("sendkey ret")
            time.sleep(1.0)
            shot(monitor, shots_dir, 13, "history_executed")

            send_text(monitor, "lang en\n")
            time.sleep(0.6)
            send_text(monitor, "clear\nhelp\n")
            time.sleep(1.0)
            shot(monitor, shots_dir, 14, "help")

            send_text(monitor, "clear\nuptime\n")
            time.sleep(0.8)
            shot(monitor, shots_dir, 15, "uptime")

            send_text(monitor, 'write notes.txt "Hello from mind_os write command"\n')
            time.sleep(1.2)
            shot(monitor, shots_dir, 16, "write_create")

            send_text(monitor, "cat notes.txt\n")
            time.sleep(1.0)
            shot(monitor, shots_dir, 17, "cat_written")

            send_text(monitor, 'write notes.txt "Rewritten line"\n')
            time.sleep(1.2)
            shot(monitor, shots_dir, 18, "write_overwrite")

            send_text(monitor, "cat notes.txt\n")
            time.sleep(1.0)
            shot(monitor, shots_dir, 19, "cat_overwritten")

            send_text(monitor, "clear\ndrive b\n")
            time.sleep(0.8)
            send_text(monitor, 'write "notes b.txt" "Written through AHCI MSI"\n')
            time.sleep(1.2)
            send_text(monitor, "cat notes b.txt\n")
            time.sleep(1.0)
            shot(monitor, shots_dir, 20, "write_ahci")

            send_text(monitor, "clear\ndrive c\n")
            time.sleep(0.8)
            send_text(monitor, 'write "notes c.txt" "Written through NVMe MSI-X"\n')
            time.sleep(1.2)
            send_text(monitor, "cat notes c.txt\n")
            time.sleep(1.0)
            shot(monitor, shots_dir, 21, "write_nvme")

            try:
                monitor.command("quit")
            except OSError:
                pass
            time.sleep(1.0)
        finally:
            if proc.poll() is None:
                proc.kill()
                proc.wait(timeout=10)

    log_success(f"Скриншоти у {shots_dir}")
    return 0


def shot(monitor: HmpMonitor, shots_dir: Path, index: int, name: str) -> None:
    ppm_path = shots_dir / f"shot_{index:02d}_{name}.ppm"
    screendump(monitor, ppm_path)
    ppm_to_png(ppm_path, ppm_path.with_suffix(".png"))
    log_success(f"shot_{index:02d}_{name}")


if __name__ == "__main__":
    raise SystemExit(main())
