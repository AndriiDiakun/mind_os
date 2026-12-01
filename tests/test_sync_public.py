from pathlib import Path

import pytest

from scripts.sync import (
    SyncError,
    apply_plan,
    build_plan,
    collect_source,
    resolve_paths,
)


def make_source(root: Path) -> Path:
    source = root / "private"
    (source / "src").mkdir(parents=True)
    (source / "src" / "main.rs").write_text("fn main() {}\n", encoding="utf-8")
    (source / "docs").mkdir()
    (source / "docs" / "VISION.md").write_text("vision\n", encoding="utf-8")
    (source / "scripts" / "__pycache__").mkdir(parents=True)
    (source / "scripts" / "__pycache__" / "tool.cpython-313.pyc").write_bytes(b"pyc")
    (source / "scripts" / "tool.py").write_text("TOOL = 1\n", encoding="utf-8")
    (source / "target").mkdir()
    (source / "target" / "build.o").write_text("build\n", encoding="utf-8")
    (source / "README.md").write_text("readme\n", encoding="utf-8")
    (source / "run.py").write_text("run\n", encoding="utf-8")
    (source / "next_session.md").write_text("private notes\n", encoding="utf-8")
    return source


def make_destination(root: Path) -> Path:
    destination = root / "public"
    (destination / ".git").mkdir(parents=True)
    (destination / ".git" / "HEAD").write_text("ref: refs/heads/main\n", encoding="utf-8")
    return destination


def test_collect_source_skips_private_and_excluded(tmp_path: Path) -> None:
    source = make_source(tmp_path)
    files = collect_source(source)

    assert "README.md" in files
    assert "run.py" in files
    assert "src/main.rs" in files
    assert "scripts/tool.py" in files
    assert "next_session.md" not in files
    assert not any(rel.startswith("target/") for rel in files)
    assert not any("__pycache__" in rel for rel in files)


def test_internal_demo_paths_are_never_published(tmp_path: Path) -> None:
    source = make_source(tmp_path)
    (source / "docs" / "demo").mkdir()
    (source / "docs" / "demo" / "storyboard.md").write_text("internal\n", encoding="utf-8")
    (source / "scripts" / "demo").mkdir()
    (source / "scripts" / "demo" / "demo.py").write_text("TOOL = 1\n", encoding="utf-8")
    (source / "scripts" / "demo_run.py").write_text("TOOL = 2\n", encoding="utf-8")

    files = collect_source(source)

    assert "docs/VISION.md" in files
    assert "scripts/tool.py" in files
    assert not any(rel.startswith("docs/demo/") for rel in files)
    assert not any(rel.startswith("scripts/demo/") for rel in files)
    assert "scripts/demo_run.py" not in files

    destination = make_destination(tmp_path)
    (destination / "docs" / "demo").mkdir(parents=True)
    (destination / "docs" / "demo" / "storyboard.md").write_text("stale\n", encoding="utf-8")

    plan = build_plan(source, destination)

    assert plan.removals == ("docs/demo/storyboard.md",)

    apply_plan(plan, source, destination)

    assert not (destination / "docs" / "demo").exists()


def test_plan_and_apply_mirror_tree(tmp_path: Path) -> None:
    source = make_source(tmp_path)
    destination = make_destination(tmp_path)
    (destination / "src").mkdir()
    (destination / "src" / "stale.rs").write_text("old\n", encoding="utf-8")
    (destination / "target").mkdir()
    (destination / "target" / "junk.o").write_text("junk\n", encoding="utf-8")
    (destination / "notes.txt").write_text("scratch\n", encoding="utf-8")

    plan = build_plan(source, destination)

    assert set(plan.copies) == {"README.md", "docs/VISION.md", "run.py", "scripts/tool.py", "src/main.rs"}
    assert plan.updates == ()
    assert plan.removals == ("src/stale.rs",)
    assert plan.root_removals == ("notes.txt",)
    assert plan.unchanged == 0
    assert plan.total == 5

    apply_plan(plan, source, destination)

    assert (destination / "src" / "main.rs").read_text(encoding="utf-8") == "fn main() {}\n"
    assert not (destination / "src" / "stale.rs").exists()
    assert not (destination / "notes.txt").exists()
    assert (destination / "target" / "junk.o").is_file()
    assert (destination / ".git" / "HEAD").is_file()


def test_second_run_is_idempotent(tmp_path: Path) -> None:
    source = make_source(tmp_path)
    destination = make_destination(tmp_path)
    apply_plan(build_plan(source, destination), source, destination)

    plan = build_plan(source, destination)

    assert plan.changed is False
    assert plan.unchanged == 5


def test_update_detects_same_size_change(tmp_path: Path) -> None:
    source = make_source(tmp_path)
    destination = make_destination(tmp_path)
    apply_plan(build_plan(source, destination), source, destination)
    (destination / "README.md").write_text("stale\n", encoding="utf-8")

    plan = build_plan(source, destination)

    assert plan.copies == ()
    assert plan.updates == ("README.md",)

    apply_plan(plan, source, destination)

    assert (destination / "README.md").read_text(encoding="utf-8") == "readme\n"


def test_caches_are_removed(tmp_path: Path) -> None:
    source = make_source(tmp_path)
    destination = make_destination(tmp_path)
    apply_plan(build_plan(source, destination), source, destination)
    cache = destination / "scripts" / "__pycache__"
    cache.mkdir()
    (cache / "tool.cpython-313.pyc").write_bytes(b"pyc")

    plan = build_plan(source, destination)

    assert plan.caches == ("scripts/__pycache__/tool.cpython-313.pyc",)
    assert plan.removals == ()

    apply_plan(plan, source, destination)

    assert not cache.exists()
    assert (destination / "scripts" / "tool.py").is_file()


def test_empty_directory_is_pruned(tmp_path: Path) -> None:
    source = make_source(tmp_path)
    destination = make_destination(tmp_path)
    apply_plan(build_plan(source, destination), source, destination)
    (source / "docs" / "VISION.md").unlink()

    plan = build_plan(source, destination)

    assert plan.removals == ("docs/VISION.md",)

    apply_plan(plan, source, destination)

    assert not (destination / "docs").exists()


def test_plan_does_not_touch_destination(tmp_path: Path) -> None:
    source = make_source(tmp_path)
    destination = make_destination(tmp_path)
    (destination / "src").mkdir()
    (destination / "src" / "stale.rs").write_text("old\n", encoding="utf-8")
    before = sorted(path.relative_to(destination).as_posix() for path in destination.rglob("*"))

    build_plan(source, destination)

    after = sorted(path.relative_to(destination).as_posix() for path in destination.rglob("*"))
    assert after == before


def test_resolve_paths_rejects_same_and_nested(tmp_path: Path) -> None:
    source = make_source(tmp_path)

    with pytest.raises(SyncError):
        resolve_paths(source, source)
    with pytest.raises(SyncError):
        resolve_paths(source, source / "src")
    with pytest.raises(SyncError):
        resolve_paths(source, tmp_path)


def test_resolve_paths_requires_git_or_force(tmp_path: Path) -> None:
    source = make_source(tmp_path)
    plain = tmp_path / "plain"
    plain.mkdir()
    missing = tmp_path / "missing"

    with pytest.raises(SyncError):
        resolve_paths(source, plain)
    with pytest.raises(SyncError):
        resolve_paths(source, missing)

    _, resolved_plain = resolve_paths(source, plain, require_git=False)
    _, resolved_missing = resolve_paths(source, missing, require_git=False)

    assert resolved_plain == plain.resolve()
    assert resolved_missing == missing.resolve()


def test_force_sync_creates_missing_destination(tmp_path: Path) -> None:
    source = make_source(tmp_path)
    destination = tmp_path / "fresh"

    plan = build_plan(source, destination)

    assert plan.removals == ()
    assert plan.root_removals == ()

    apply_plan(plan, source, destination)

    assert (destination / "README.md").read_text(encoding="utf-8") == "readme\n"
    assert (destination / "docs" / "VISION.md").is_file()
