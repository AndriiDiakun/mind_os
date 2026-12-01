from __future__ import annotations

import filecmp
import shutil
from dataclasses import dataclass
from pathlib import Path

PUBLIC_DIRS = ("src", "scripts", "tests", "docs", ".github", ".cargo")
PUBLIC_FILES = (
    "README.md",
    "README.uk.md",
    "LICENSE",
    "NOTICE",
    "LICENSES.md",
    "CITATION.cff",
    "Cargo.toml",
    "Cargo.lock",
    "build.rs",
    "rust-toolchain.toml",
    ".gitignore",
    ".gitattributes",
    "run.py",
    "sync_public.py",
)
INTERNAL_PATHS = ("docs/demo", "scripts/demo", "scripts/demo_run.py")
EXCLUDE_DIRS = frozenset({"__pycache__", "target", "dist", ".pytest_cache"})
EXCLUDE_SUFFIXES = (".pyc",)
ROOT_KEEP = frozenset(PUBLIC_DIRS) | frozenset(PUBLIC_FILES) | EXCLUDE_DIRS | {".git"}


class SyncError(RuntimeError):
    pass


@dataclass(frozen=True)
class SyncPlan:
    copies: tuple[str, ...] = ()
    updates: tuple[str, ...] = ()
    removals: tuple[str, ...] = ()
    root_removals: tuple[str, ...] = ()
    caches: tuple[str, ...] = ()
    unchanged: int = 0

    @property
    def total(self) -> int:
        return self.unchanged + len(self.copies) + len(self.updates)

    @property
    def changed_entries(self) -> int:
        return (
            len(self.copies)
            + len(self.updates)
            + len(self.removals)
            + len(self.root_removals)
            + len(self.caches)
        )

    @property
    def changed(self) -> bool:
        return self.changed_entries > 0


def resolve_paths(source: Path, destination: Path, *, require_git: bool = True) -> tuple[Path, Path]:
    src = source.resolve()
    dst = destination.expanduser().resolve()
    if not src.is_dir():
        raise SyncError(f"Тека джерела не існує: {src}")
    if src == dst:
        raise SyncError("Тека призначення збігається з джерелом")
    if dst.is_relative_to(src) or src.is_relative_to(dst):
        raise SyncError("Тека призначення не може бути вкладеною в джерело або містити його")
    if require_git:
        if not dst.exists():
            raise SyncError(f"Тека призначення не існує: {dst} (клонуйте репозиторій або додайте --force)")
        if not (dst / ".git").exists():
            raise SyncError(
                f"У теці призначення немає .git: {dst} — це захист від випадкового видалення (обхід: --force)"
            )
    return src, dst


def _is_excluded(rel: str) -> bool:
    parts = rel.split("/")
    if any(part in EXCLUDE_DIRS for part in parts[:-1]):
        return True
    return parts[-1].endswith(EXCLUDE_SUFFIXES)


def _is_internal(rel: str) -> bool:
    return any(rel == path or rel.startswith(f"{path}/") for path in INTERNAL_PATHS)


def _walk(root: Path, base: Path) -> dict[str, Path]:
    files: dict[str, Path] = {}
    if not root.is_dir():
        return files
    for path in root.rglob("*"):
        if not (path.is_file() or path.is_symlink()):
            continue
        files[path.relative_to(base).as_posix()] = path
    return files


def collect_source(source: Path) -> dict[str, Path]:
    files: dict[str, Path] = {}
    for name in PUBLIC_DIRS:
        for rel, path in _walk(source / name, source).items():
            if not _is_excluded(rel) and not _is_internal(rel):
                files[rel] = path
    for name in PUBLIC_FILES:
        path = source / name
        if path.is_file():
            files[name] = path
    return files


def collect_destination(destination: Path) -> dict[str, Path]:
    files: dict[str, Path] = {}
    for name in PUBLIC_DIRS:
        files.update(_walk(destination / name, destination))
    for name in PUBLIC_FILES:
        path = destination / name
        if path.is_file():
            files[name] = path
    return files


def _same_content(a: Path, b: Path) -> bool:
    if a.is_symlink() or b.is_symlink():
        return False
    try:
        if a.stat().st_size != b.stat().st_size:
            return False
    except OSError:
        return False
    return filecmp.cmp(a, b, shallow=False)


def build_plan(source: Path, destination: Path) -> SyncPlan:
    source_files = collect_source(source)
    destination_files = collect_destination(destination)
    copies: list[str] = []
    updates: list[str] = []
    unchanged = 0
    for rel, src in sorted(source_files.items()):
        if rel not in destination_files:
            copies.append(rel)
        elif _same_content(src, destination_files[rel]):
            unchanged += 1
        else:
            updates.append(rel)
    removals: list[str] = []
    caches: list[str] = []
    for rel in sorted(destination_files):
        if rel in source_files:
            continue
        if _is_excluded(rel):
            caches.append(rel)
        else:
            removals.append(rel)
    root_removals = []
    if destination.is_dir():
        root_removals = sorted(entry.name for entry in destination.iterdir() if entry.name not in ROOT_KEEP)
    return SyncPlan(
        copies=tuple(copies),
        updates=tuple(updates),
        removals=tuple(removals),
        root_removals=tuple(root_removals),
        caches=tuple(caches),
        unchanged=unchanged,
    )


def _remove_entry(path: Path) -> None:
    if path.is_symlink() or path.is_file():
        path.unlink()
    elif path.is_dir():
        shutil.rmtree(path)


def prune_empty_dirs(destination: Path) -> None:
    for name in PUBLIC_DIRS:
        root = destination / name
        if not root.is_dir() or root.is_symlink():
            continue
        nested = sorted(
            (path for path in root.rglob("*") if path.is_dir()),
            key=lambda path: len(path.parts),
            reverse=True,
        )
        for path in nested:
            if not path.is_symlink() and not any(path.iterdir()):
                path.rmdir()
        if not any(root.iterdir()):
            root.rmdir()


def apply_plan(plan: SyncPlan, source: Path, destination: Path) -> None:
    for rel in plan.removals:
        _remove_entry(destination / rel)
    for name in plan.root_removals:
        _remove_entry(destination / name)
    for rel in plan.caches:
        _remove_entry(destination / rel)
    for name in PUBLIC_DIRS:
        path = destination / name
        if path.is_symlink() or (path.exists() and not path.is_dir()):
            _remove_entry(path)
    for rel in plan.copies + plan.updates:
        src = source / rel
        dst = destination / rel
        if dst.is_dir() and not dst.is_symlink():
            _remove_entry(dst)
        dst.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(src, dst)
    prune_empty_dirs(destination)
