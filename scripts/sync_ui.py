from __future__ import annotations

from pathlib import Path

from rich.console import Console
from rich.prompt import Prompt

from scripts.logger import (
    log_error,
    log_header,
    log_info,
    log_step,
    log_success,
    log_table,
    log_warning,
)
from scripts.sync import SyncError, SyncPlan, apply_plan, build_plan, resolve_paths

console = Console()

PLAN_GROUPS = (
    ("copies", "Нові файли", "green", "будуть скопійовані"),
    ("updates", "Оновлення", "yellow", "вміст відрізняється"),
    ("removals", "Видалення з копії", "red", "немає в джерелі"),
    ("root_removals", "Зайве в корені", "red", "не входить у публічний набір"),
    ("caches", "Кеш", "magenta", "__pycache__ / *.pyc"),
)

MENU_ITEMS = (
    ("1", "🔄 Синхронізувати публічну копію"),
    ("2", "👁  Попередній перегляд (нічого не змінює)"),
    ("3", "🔍 Перевірити розбіжності"),
    ("4", "📁 Змінити теку призначення"),
    ("0", "🚪 Вийти"),
)


def render_paths(plan: SyncPlan) -> None:
    for attr, label, style, _ in PLAN_GROUPS:
        items = getattr(plan, attr)
        if not items:
            continue
        console.print(f"  [bold {style}]{label}[/bold {style}]")
        for item in items:
            console.print(f"    [dim]{item}[/dim]")


def render_plan(plan: SyncPlan, *, verbose: bool = False) -> None:
    rows = [
        (label, f"[{style}]{len(getattr(plan, attr))}[/{style}]", hint)
        for attr, label, style, hint in PLAN_GROUPS
    ]
    rows.append(("Без змін", f"[dim]{plan.unchanged}[/dim]", "збігається побайтово"))
    log_table(f"📋 Публічна копія: {plan.total} файлів", rows)
    if verbose:
        render_paths(plan)


def perform_sync(
    source: Path,
    destination: Path,
    *,
    dry_run: bool = False,
    check_only: bool = False,
    verbose: bool = False,
    force: bool = False,
    confirm: bool = False,
) -> int:
    try:
        src, dst = resolve_paths(source, destination, require_git=not force)
    except SyncError as exc:
        log_error(str(exc))
        return 1
    log_info(f"source:      {src}")
    log_info(f"destination: {dst}")
    log_step("Сканування джерела")
    plan = build_plan(src, dst)
    log_step("Порівняння з призначенням")
    render_plan(plan, verbose=verbose)
    if check_only:
        if plan.changed:
            log_warning(f"Розбіжностей: {plan.changed_entries} — публічна копія не актуальна")
            return 1
        log_success("Розбіжностей немає")
        return 0
    if not plan.changed:
        log_success("Публічна копія вже актуальна")
        return 0
    if dry_run:
        log_info("Режим перегляду: жодного файлу не змінено")
        return 0
    if confirm and (plan.removals or plan.root_removals):
        removals = len(plan.removals) + len(plan.root_removals)
        answer = Prompt.ask(
            f"[bold yellow]Буде видалено записів: {removals}. Продовжити?[/bold yellow]",
            choices=["y", "n"],
            default="n",
        )
        if answer != "y":
            log_info("Скасовано")
            return 0
    log_step("Синхронізація")
    apply_plan(plan, src, dst)
    log_success(
        f"Готово: скопійовано {len(plan.copies)}, оновлено {len(plan.updates)}, "
        f"видалено {len(plan.removals) + len(plan.root_removals)}, "
        f"очищено кешу {len(plan.caches)}, без змін {plan.unchanged}"
    )
    if (dst / ".git").is_dir():
        log_info(f'Перед комітом у публічному репо: git -C "{dst}" add -A')
    return 0


def print_menu(destination: Path) -> None:
    console.print("\n[bold cyan]─── Публікація Mind OS ───[/bold cyan]")
    for key, label in MENU_ITEMS:
        console.print(f" [bold yellow]{key}[/bold yellow] │ {label}")
    console.print("[bold cyan]──────────────────────────[/bold cyan]")
    console.print(f"[dim]destination: {destination}[/dim]")


def run_interactive_menu(source: Path, destination: Path) -> int:
    log_header("🌌 Mind OS · Публікація", "Дзеркалювання приватного репо у публічну копію")
    log_info(f"source: {source}")
    current = destination
    while True:
        print_menu(current)
        choice = Prompt.ask(
            "\n[bold green]Виберіть дію[/bold green]",
            choices=[key for key, _ in MENU_ITEMS],
            default="1",
        )
        if choice == "0":
            log_info("Завершення роботи. До зустрічі!")
            return 0
        if choice == "1":
            perform_sync(source, current, confirm=True)
        elif choice == "2":
            perform_sync(source, current, dry_run=True, verbose=True)
        elif choice == "3":
            perform_sync(source, current, check_only=True, verbose=True)
        elif choice == "4":
            raw = Prompt.ask("Нова тека призначення", default=str(current)).strip()
            if raw:
                current = Path(raw).expanduser()
