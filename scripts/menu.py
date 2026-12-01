from rich.console import Console
from rich.prompt import Prompt
from scripts.builder import build_project, check_project, clean_project, ensure_uefi_target
from scripts.config import ProjectConfig
from scripts.logger import log_header, log_info, log_table
from scripts.packager import deploy_usb, package_all
from scripts.runner import launch_qemu, prepare_boot_disk, run_system_test

console = Console()


def show_diagnostics(config: ProjectConfig) -> None:
    cargo = config.find_cargo()
    rustc = config.find_rustc()
    rustup = config.find_rustup()
    qemu = config.find_qemu()
    ovmf = config.find_ovmf()
    binary = config.efi_binary(release=True)
    rows = [
        ("Rust Compiler (rustc)", "[green]OK[/green]" if rustc else "[red]Відсутній[/red]", str(rustc or "Не знайдено")),
        ("Cargo Manager", "[green]OK[/green]" if cargo else "[red]Відсутній[/red]", str(cargo or "Не знайдено")),
        ("Rustup Toolchain", "[green]OK[/green]" if rustup else "[red]Відсутній[/red]", str(rustup or "Не знайдено")),
        ("QEMU Emulator", "[green]OK[/green]" if qemu else "[red]Відсутній[/red]", str(qemu or "Не знайдено")),
        ("OVMF UEFI Firmware", "[green]OK[/green]" if ovmf else "[yellow]Відсутня[/yellow]", str(ovmf or "Не знайдено")),
        ("Release Binary (.efi)", "[green]Зібрано[/green]" if binary.is_file() else "[dim]Не зібрано[/dim]", str(binary if binary.is_file() else "Потрібна збірка")),
    ]
    log_table("📊 Діагностика середовища розробки", rows)


def print_menu() -> None:
    menu_items = [
        ("1", "🚀 Зібрати та запустити в QEMU (Release)"),
        ("2", "🛠️  Зібрати проект (Release)"),
        ("3", "🔧 Зібрати проект (Debug)"),
        ("4", "🔍 Перевірити код (cargo check)"),
        ("5", "🧪 Запустити автоматичний тест завантаження"),
        ("6", "🧹 Очистити каталог збірки (cargo clean)"),
        ("7", "📊 Показати статус системи та діагностику"),
        ("8", "📦 Створити USB-дистрибутив (тека + образ для Rufus/Etcher)"),
        ("9", "💾 Зібрати та скопіювати EFI на флешку (BOOTX64.EFI)"),
        ("0", "🚪 Вийти"),
    ]
    console.print("\n[bold cyan]─── Головне меню управління Mind OS ───[/bold cyan]")
    for key, label in menu_items:
        console.print(f" [bold yellow]{key}[/bold yellow] │ {label}")
    console.print("[bold cyan]──────────────────────────────────────[/bold cyan]")


def run_interactive_menu(config: ProjectConfig) -> None:
    log_header("🌌 Mind OS Management Console", "Інструмент збірки, тестування та запуску Bare Metal OS")
    while True:
        print_menu()
        choice = Prompt.ask("\n[bold green]Виберіть дію[/bold green]", choices=["1", "2", "3", "4", "5", "6", "7", "8", "9", "0"], default="1")
        if choice == "0":
            log_info("Завершення роботи. До зустрічі!")
            break
        elif choice == "1":
            if ensure_uefi_target(config) and build_project(config, release=True) and prepare_boot_disk(config, release=True):
                launch_qemu(config, release=True)
        elif choice == "2":
            if ensure_uefi_target(config):
                build_project(config, release=True)
        elif choice == "3":
            if ensure_uefi_target(config):
                build_project(config, release=False)
        elif choice == "4":
            check_project(config)
        elif choice == "5":
            if ensure_uefi_target(config) and build_project(config, release=True):
                run_system_test(config)
        elif choice == "6":
            clean_project(config)
        elif choice == "7":
            show_diagnostics(config)
        elif choice == "8":
            if ensure_uefi_target(config) and build_project(config, release=True):
                package_all(config, release=True)
        elif choice == "9":
            if ensure_uefi_target(config) and build_project(config, release=True):
                letter = Prompt.ask("Літера диска (Enter — визначити автоматично)", default="").strip().upper()
                deploy_usb(config, letter or None)
