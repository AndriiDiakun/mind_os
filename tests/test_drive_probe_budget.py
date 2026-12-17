import re
from pathlib import Path

from tests.rust_unit import ROOT

SCAN_CALL = re.compile(r"scan_partitions\(\s*&?[\w.]+\)")
BUDGET_CALL = re.compile(r"scan_partitions\(\s*&\w+\)")
BUDGET_CONST = re.compile(r"const (\w+MS): u64 = ([\d_]+);")

VFS = ROOT / "src" / "kernel" / "fs" / "vfs.rs"
SYSINFO = ROOT / "src" / "kernel" / "sysinfo.rs"


def sources() -> list[Path]:
    return sorted((ROOT / "src").rglob("*.rs"))


def test_scan_callers_pass_a_budget() -> None:
    offenders = []
    for path in sources():
        if path.name == "partition.rs":
            continue
        text = path.read_text(encoding="utf-8")
        for call in SCAN_CALL.findall(text):
            if not BUDGET_CALL.search(call):
                offenders.append(f"{path.relative_to(ROOT).as_posix()}: {call}")
    assert offenders == []


def test_every_budget_limits_access_count() -> None:
    for path in sources():
        text = path.read_text(encoding="utf-8")
        for line in text.splitlines():
            if "BudgetDevice::new(" in line:
                assert ".limited(" in line, f"{path.name}: {line.strip()}"


def test_drive_report_reads_only_the_cache() -> None:
    text = SYSINFO.read_text(encoding="utf-8")
    assert "scan_partitions" not in text
    assert "partition::" not in text


def test_probe_budgets_are_bounded() -> None:
    text = VFS.read_text(encoding="utf-8")
    budgets = {
        name: int(value.replace("_", ""))
        for name, value in BUDGET_CONST.findall(text)
    }
    assert {"PROBE_BUDGET_MS", "PROBE_RETRY_MS", "MOUNT_BUDGET_MS"} <= set(budgets)
    assert all(0 < value <= 10_000 for value in budgets.values())
    retry = int(re.search(r"const PROBE_RETRY_MS: u64 = ([\d_]+);", text).group(1).replace("_", ""))
    assert retry > budgets["PROBE_BUDGET_MS"]


def test_probe_cache_is_invalidated_on_rescan() -> None:
    text = VFS.read_text(encoding="utf-8")
    start = text.find("pub fn rescan_usb")
    end = text.find("pub fn current_context")
    body = text[start:end]
    assert "DriveProbe::default()" in body
    assert "Arc::ptr_eq" in text
