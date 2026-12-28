import argparse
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
KEYMAP.update({" ": "spc", ".": "dot", "-": "minus", "=": "equal", ",": "comma", "\n": "ret", '"': "shift-apostrophe", "_": "shift-minus", ":": "shift-semicolon", "/": "slash", "\\": "backslash"})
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


def move_mouse_relative(monitor: HmpMonitor, dx: int, dy: int) -> None:
    while dx != 0 or dy != 0:
        step_x = max(-120, min(120, dx))
        step_y = max(-120, min(120, dy))
        monitor.command(f"mouse_move {step_x} {step_y}")
        time.sleep(0.02)
        dx -= step_x
        dy -= step_y


def move_mouse_to(monitor: HmpMonitor, x: int, y: int) -> None:
    for _ in range(20):
        monitor.command("mouse_move -120 -120")
        time.sleep(0.02)
    move_mouse_relative(monitor, x, y)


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


def shot(monitor: HmpMonitor, shots_dir: Path, index: int, name: str) -> None:
    ppm_path = shots_dir / f"shot_{index:02d}_{name}.ppm"
    screendump(monitor, ppm_path)
    ppm_to_png(ppm_path, ppm_path.with_suffix(".png"))
    log_success(f"shot_{index:02d}_{name}")


def wait_for_serial(path: Path, marker: str, timeout: float) -> bool:
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        try:
            if path.is_file() and marker in path.read_text(errors="ignore"):
                return True
        except OSError:
            pass
        time.sleep(0.1)
    return False


def main() -> int:
    parser = argparse.ArgumentParser(description="Automated UI verification via QEMU HMP")
    parser.add_argument("--image", type=Path, default=None, help="Disk image to boot (default: regenerated test disk)")
    parser.add_argument("--recovery", action="store_true", help="Boot into recovery with F11 and verify the kernel console")
    args = parser.parse_args()
    config = get_default_config()
    qemu = config.find_qemu()
    ovfm = config.find_ovmf()
    if qemu is None or ovfm is None:
        log_error("QEMU or OVMF was not found")
        return 1

    shots_dir = config.root_dir / "target" / "ui_probe"
    shots_dir.mkdir(parents=True, exist_ok=True)

    if args.image is not None:
        fat_image = args.image.resolve()
        if not fat_image.is_file():
            log_error(f"Image was not found: {fat_image}")
            return 1
        log_step(f"Verifying image: {fat_image.name}")
    else:
        from scripts.runner import prepare_boot_disk

        if not prepare_boot_disk(config):
            log_error("Failed to create FAT32 disk")
            return 1
        fat_image = config.fat_disk_image

    port = free_port()
    qemu_log = shots_dir / "qemu.log"
    serial_log = shots_dir / "serial.log"
    serial_log.unlink(missing_ok=True)
    log_step(f"Starting QEMU (HMP port {port})")
    with qemu_log.open("wb") as log:
        proc = subprocess.Popen(
            [
                str(qemu),
                "-m", "256M",
                "-cpu", "max",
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
                "-serial", f"file:{serial_log.as_posix()}",
                "-monitor", f"tcp:127.0.0.1:{port},server,nowait",
            ],
            cwd=config.root_dir,
            stdout=log,
            stderr=subprocess.STDOUT,
        )

        try:
            monitor = HmpMonitor(port)
            if args.recovery:
                log_step("Waiting for kernel start for F11")
                if not wait_for_serial(serial_log, "BOOT: journal enabled", 30.0):
                    log_error("Kernel did not report startup")
                    return 1
                for _ in range(24):
                    monitor.command("sendkey f11")
                    time.sleep(0.1)
                log_step(f"Waiting {BOOT_WAIT:.0f} s for boot")
                time.sleep(BOOT_WAIT)
                shot(monitor, shots_dir, 0, "recovery_home")

                send_text(monitor, "help\n")
                time.sleep(1.0)
                shot(monitor, shots_dir, 1, "recovery_help")

                send_text(monitor, "drives\n")
                time.sleep(0.9)
                shot(monitor, shots_dir, 2, "recovery_drives")

                send_text(monitor, "int3\n")
                time.sleep(0.8)
                shot(monitor, shots_dir, 3, "recovery_int3")

                send_text(monitor, "mem\n")
                time.sleep(0.8)
                shot(monitor, shots_dir, 4, "recovery_mem")

                send_text(monitor, "paging\n")
                time.sleep(0.8)
                shot(monitor, shots_dir, 5, "recovery_paging")

                send_text(monitor, "pwd\n")
                time.sleep(0.6)
                shot(monitor, shots_dir, 6, "recovery_pwd")

                send_text(monitor, "mkdir rcprobe\n")
                time.sleep(0.8)
                send_text(monitor, "cd rcprobe\n")
                time.sleep(0.8)
                send_text(monitor, 'write rc.txt "recovery file"\n')
                time.sleep(0.8)
                send_text(monitor, "cat rc.txt\n")
                time.sleep(0.8)
                shot(monitor, shots_dir, 7, "recovery_write_cat")

                send_text(monitor, "ls\n")
                time.sleep(0.8)
                shot(monitor, shots_dir, 8, "recovery_ls")

                send_text(monitor, "rm rc.txt\n")
                time.sleep(0.8)
                send_text(monitor, "cd ..\n")
                time.sleep(0.6)
                send_text(monitor, "rmdir rcprobe\n")
                time.sleep(0.8)
                shot(monitor, shots_dir, 9, "recovery_rmdir")

                send_text(monitor, "start\n")
                time.sleep(2.0)
                shot(monitor, shots_dir, 10, "recovery_start_ring3")

                send_text(monitor, "run hello\n")
                time.sleep(3.5)
                shot(monitor, shots_dir, 11, "recovery_start_program")

                send_text(monitor, "exit\n")
                time.sleep(1.5)
                shot(monitor, shots_dir, 12, "recovery_after_exit")

                send_text(monitor, "reboot recovery\n")
                time.sleep(BOOT_WAIT)
                shot(monitor, shots_dir, 13, "recovery_reboot")
            else:
                log_step(f"Waiting {BOOT_WAIT:.0f} s for boot")
                time.sleep(BOOT_WAIT)
                shot(monitor, shots_dir, 0, "ring3_home")

                send_text(monitor, "help\n")
                time.sleep(1.0)
                shot(monitor, shots_dir, 1, "ring3_help")

                send_text(monitor, "ls\n")
                time.sleep(1.0)
                shot(monitor, shots_dir, 2, "ring3_ls")

                send_text(monitor, "pwd\n")
                time.sleep(0.6)
                shot(monitor, shots_dir, 3, "ring3_pwd")

                send_text(monitor, 'write notes.txt "Hello from user mode"\n')
                time.sleep(1.0)
                send_text(monitor, "cat notes.txt\n")
                time.sleep(1.0)
                shot(monitor, shots_dir, 4, "ring3_write_cat")

                send_text(monitor, "rm notes.txt\n")
                time.sleep(0.8)
                shot(monitor, shots_dir, 5, "ring3_rm")

                send_text(monitor, "mkdir shellprobe\n")
                time.sleep(0.8)
                send_text(monitor, "cd shellprobe\n")
                time.sleep(0.8)
                send_text(monitor, "write note.txt probe\n")
                time.sleep(0.8)
                send_text(monitor, "cat note.txt\n")
                time.sleep(0.8)
                send_text(monitor, "rm note.txt\n")
                time.sleep(0.8)
                send_text(monitor, "cd ..\n")
                time.sleep(0.8)
                send_text(monitor, "rmdir shellprobe\n")
                time.sleep(0.8)
                shot(monitor, shots_dir, 6, "ring3_mkdir")

                send_text(monitor, "drives\n")
                time.sleep(0.9)
                shot(monitor, shots_dir, 7, "ring3_drives")

                send_text(monitor, "drive a\n")
                time.sleep(0.9)
                shot(monitor, shots_dir, 8, "ring3_drive")

                send_text(monitor, "mem\n")
                time.sleep(0.8)
                shot(monitor, shots_dir, 9, "ring3_mem")

                send_text(monitor, "cpu\n")
                time.sleep(0.8)
                shot(monitor, shots_dir, 10, "ring3_cpu")

                send_text(monitor, "info\n")
                time.sleep(0.8)
                shot(monitor, shots_dir, 11, "ring3_info")

                send_text(monitor, "about\n")
                time.sleep(0.8)
                shot(monitor, shots_dir, 12, "ring3_about")

                send_text(monitor, "keys\n")
                time.sleep(0.6)
                shot(monitor, shots_dir, 13, "ring3_keys")

                send_text(monitor, "lang uk\nclear\ninfo\n")
                time.sleep(0.9)
                shot(monitor, shots_dir, 14, "ring3_info_uk")

                send_text(monitor, "lang en\nclear\nuptime\n")
                time.sleep(0.8)
                shot(monitor, shots_dir, 15, "ring3_uptime")

                send_text(monitor, "clear\n")
                time.sleep(0.8)
                send_text(monitor, "echo after clear\n")
                time.sleep(0.6)
                shot(monitor, shots_dir, 16, "ring3_clear")

                send_text(monitor, "exit\n")
                time.sleep(1.5)
                shot(monitor, shots_dir, 17, "ring3_restarted")

                send_text(monitor, "run hello.mxe\n")
                time.sleep(3.0)
                send_text(monitor, "pwd\n")
                time.sleep(0.8)
                shot(monitor, shots_dir, 18, "ring3_run_elf")

                send_text(monitor, "run hello\n")
                time.sleep(3.0)
                shot(monitor, shots_dir, 19, "ring3_run_plain")

                send_text(monitor, "hello\n")
                time.sleep(3.0)
                shot(monitor, shots_dir, 20, "ring3_run_bare")

                send_text(monitor, "run no_such_file\n")
                time.sleep(0.8)
                shot(monitor, shots_dir, 21, "ring3_run_missing")

                send_text(monitor, "write editme.txt hello\n")
                time.sleep(0.9)
                send_text(monitor, "edit editme.txt\n")
                time.sleep(1.2)
                send_text(monitor, "abc")
                time.sleep(0.5)
                monitor.command("sendkey left")
                time.sleep(0.2)
                monitor.command("sendkey left")
                time.sleep(0.2)
                send_text(monitor, "X")
                time.sleep(0.4)
                shot(monitor, shots_dir, 22, "ring3_editor")
                for _ in range(12):
                    monitor.command("mouse_move -54 -36")
                    time.sleep(0.02)
                time.sleep(0.5)
                for _ in range(11):
                    monitor.command("mouse_move 6 13")
                    time.sleep(0.02)
                time.sleep(0.5)
                monitor.command("mouse_button 1")
                time.sleep(0.2)
                monitor.command("mouse_button 0")
                time.sleep(0.4)
                send_text(monitor, "Q")
                time.sleep(0.4)
                shot(monitor, shots_dir, 23, "ring3_editor_click")
                monitor.command("sendkey ctrl-s")
                time.sleep(0.7)
                shot(monitor, shots_dir, 24, "ring3_editor_saved")
                monitor.command("sendkey esc")
                time.sleep(0.9)
                send_text(monitor, "cat editme.txt\n")
                time.sleep(0.9)
                shot(monitor, shots_dir, 25, "ring3_editor_cat")

                send_text(monitor, "edit editme.txt\n")
                time.sleep(1.1)
                send_text(monitor, "Z")
                time.sleep(0.4)
                monitor.command("sendkey esc")
                time.sleep(0.6)
                shot(monitor, shots_dir, 26, "ring3_editor_unsaved")
                monitor.command("sendkey esc")
                time.sleep(0.9)
                send_text(monitor, "cat editme.txt\n")
                time.sleep(0.9)
                shot(monitor, shots_dir, 27, "ring3_editor_discarded")
                send_text(monitor, "rm editme.txt\n")
                time.sleep(0.6)

                send_text(monitor, "\n\n\n")
                time.sleep(0.8)
                shot(monitor, shots_dir, 28, "ring3_empty_enter")

                send_text(monitor, "pwd\n")
                time.sleep(0.8)
                monitor.command("sendkey up")
                time.sleep(0.3)
                monitor.command("sendkey ret")
                time.sleep(0.9)
                shot(monitor, shots_dir, 29, "ring3_history")

                send_text(monitor, "cat BIGLOG.TXT\n")
                time.sleep(1.2)
                shot(monitor, shots_dir, 30, "ring3_cat_pager_first")
                send_text(monitor, " ")
                time.sleep(0.8)
                shot(monitor, shots_dir, 31, "ring3_cat_pager_next")
                send_text(monitor, "q")
                time.sleep(0.8)
                shot(monitor, shots_dir, 32, "ring3_cat_pager_quit")

                send_text(monitor, "chat TEST.GGUF -n 16 --log CHATLOG.TXT\n")
                time.sleep(2.0)
                send_text(monitor, "hi\n")
                time.sleep(3.0)
                shot(monitor, shots_dir, 33, "ring3_chat_after_answer")
                send_text(monitor, "\n")
                time.sleep(1.0)
                shot(monitor, shots_dir, 34, "ring3_chat_exit")

                send_text(monitor, "clear\n")
                time.sleep(0.6)
                send_text(monitor, 'write copycmd.txt "echo copied-ok"\n')
                time.sleep(0.9)
                send_text(monitor, "edit copycmd.txt\n")
                time.sleep(1.1)
                monitor.command("sendkey ctrl-c")
                time.sleep(0.3)
                monitor.command("sendkey esc")
                time.sleep(0.9)
                monitor.command("sendkey ctrl-v")
                time.sleep(0.4)
                shot(monitor, shots_dir, 35, "ring3_paste_command")
                monitor.command("sendkey ret")
                time.sleep(0.9)
                shot(monitor, shots_dir, 36, "ring3_paste_echo")
                send_text(monitor, "rm copycmd.txt\n")
                time.sleep(0.6)

                send_text(monitor, "clear\ncat BIGLOG.TXT\n")
                time.sleep(1.2)
                move_mouse_to(monitor, 318, 125)
                monitor.command("mouse_button 1")
                time.sleep(0.1)
                move_mouse_relative(monitor, 30, 0)
                time.sleep(0.1)
                monitor.command("mouse_button 0")
                time.sleep(0.3)
                monitor.command("sendkey ctrl-c")
                time.sleep(0.2)
                send_text(monitor, "q")
                time.sleep(0.8)
                monitor.command("sendkey ctrl-v")
                time.sleep(0.4)
                shot(monitor, shots_dir, 37, "ring3_pager_paste_command")
                monitor.command("sendkey esc")
                time.sleep(0.3)

            try:
                monitor.command("quit")
            except OSError:
                pass
            time.sleep(1.0)
        finally:
            if proc.poll() is None:
                proc.kill()
                proc.wait(timeout=10)

    log_success(f"Screenshots in {shots_dir}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
