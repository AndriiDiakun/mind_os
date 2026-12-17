from __future__ import annotations

import re
import subprocess
import time
from pathlib import Path

from scripts.logger import log_error, log_step, log_success
from scripts.ui_probe import BOOT_WAIT, HmpMonitor, free_port, ppm_to_png, screendump, send_text
from scripts.config import get_default_config

TICK_HZ = 100
TOLERANCE = 0.03


def parse_trace(path: Path) -> list[tuple[int, int]]:
    samples: list[tuple[int, int]] = []
    pattern = re.compile(r"TRACE uptime ticks=(\d+) rtc=(\d+)")
    for line in path.read_text(encoding="utf-8", errors="replace").splitlines():
        match = pattern.search(line)
        if match:
            samples.append((int(match.group(1)), int(match.group(2))))
    return samples


def main() -> int:
    config = get_default_config()
    qemu = config.find_qemu()
    ovfm = config.find_ovmf()
    if qemu is None or ovfm is None:
        log_error("QEMU or OVMF was not found")
        return 1

    out_dir = config.root_dir / "target" / "timer_check"
    out_dir.mkdir(parents=True, exist_ok=True)
    serial_path = out_dir / "serial.log"
    serial_path.unlink(missing_ok=True)

    from scripts.runner import prepare_boot_disk

    if not prepare_boot_disk(config):
        log_error("Failed to create FAT32 disk")
        return 1

    port = free_port()
    log_step(f"Starting QEMU (HMP port {port})")
    proc = subprocess.Popen(
        [
            str(qemu),
            "-cpu", "max",
            "-bios", str(ovfm),
            "-drive", f"format=raw,file={config.fat_disk_image.as_posix()}",
            "-device", "ich9-ahci,id=ahci0",
            "-drive", f"format=raw,file={config.ahci_disk_image.as_posix()},if=none,id=hdahci",
            "-device", "ide-hd,drive=hdahci,bus=ahci0.0",
            "-device", "nvme,id=nvme0,serial=MINDOSNVME",
            "-drive", f"format=raw,file={config.nvme_disk_image.as_posix()},if=none,id=hdnvme",
            "-device", "nvme-ns,drive=hdnvme,bus=nvme0",
            "-display", "none",
            "-serial", f"file:{serial_path.as_posix()}",
            "-monitor", f"tcp:127.0.0.1:{port},server,nowait",
        ],
        cwd=config.root_dir,
    )
    monitor: HmpMonitor | None = None
    try:
        monitor = HmpMonitor(port)
        time.sleep(BOOT_WAIT)
        send_text(monitor, "clear\nuptime\n")
        time.sleep(1.0)
        screendump(monitor, out_dir / "t0.ppm")
        ppm_to_png(out_dir / "t0.ppm", out_dir / "t0.png")

        start = time.monotonic()
        time.sleep(60.0)
        elapsed = time.monotonic() - start

        send_text(monitor, "uptime\n")
        time.sleep(1.0)
        screendump(monitor, out_dir / "t1.ppm")
        ppm_to_png(out_dir / "t1.ppm", out_dir / "t1.png")
    finally:
        if monitor is not None:
            try:
                monitor.command("quit")
            except OSError:
                pass
        if proc.poll() is None:
            proc.kill()
            proc.wait(timeout=10)

    samples = parse_trace(serial_path)
    if len(samples) < 2:
        log_error(f"No TRACE samples found: {len(samples)}")
        return 1

    (ticks0, rtc0), (ticks1, rtc1) = samples[0], samples[-1]
    delta_ticks = ticks1 - ticks0
    delta_rtc = (rtc1 - rtc0) % 86400
    expected = delta_rtc * TICK_HZ
    deviation = abs(delta_ticks - expected) / expected
    log_success(f"Wall-clock interval: {elapsed:.1f} s")
    log_success(f"Δticks={delta_ticks} Δrtc={delta_rtc} s, expected ~{expected} (±{TOLERANCE:.0%})")
    if deviation > TOLERANCE:
        log_error(f"Tick rate deviation is {deviation:.2%}")
        return 1
    log_success(f"Timer: {delta_ticks / delta_rtc:.2f} ticks/RTC-s ✅")
    log_success(f"Screenshots in {out_dir}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
