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
        ("Rust Compiler (rustc)", "[green]OK[/green]" if rustc else "[red]Missing[/red]", str(rustc or "Not found")),
        ("Cargo Manager", "[green]OK[/green]" if cargo else "[red]Missing[/red]", str(cargo or "Not found")),
        ("Rustup Toolchain", "[green]OK[/green]" if rustup else "[red]Missing[/red]", str(rustup or "Not found")),
        ("QEMU Emulator", "[green]OK[/green]" if qemu else "[red]Missing[/red]", str(qemu or "Not found")),
        ("OVMF UEFI Firmware", "[green]OK[/green]" if ovmf else "[yellow]Missing[/yellow]", str(ovmf or "Not found")),
        ("Release Binary (.efi)", "[green]Built[/green]" if binary.is_file() else "[dim]Not built[/dim]", str(binary if binary.is_file() else "Build required")),
    ]
    log_table("📊 Development Environment Diagnostics", rows)


def print_menu() -> None:
    menu_items = [
        ("1", "🚀 Build and run in QEMU (Release)"),
        ("2", "🛠️  Build project (Release)"),
        ("3", "🔧 Build project (Debug)"),
        ("4", "🔍 Check code (cargo check)"),
        ("5", "🧪 Run automated boot test"),
        ("6", "🧹 Clean build directory (cargo clean)"),
        ("7", "📊 Show system status and diagnostics"),
        ("8", "📦 Create USB distribution (folder + Rufus/Etcher image)"),
        ("9", "💾 Build and write BOOTX64.EFI + APPS programs to a USB stick"),
        ("0", "🚪 Exit"),
    ]
    console.print("\n[bold cyan]─── Mind OS Control Menu ───[/bold cyan]")
    for key, label in menu_items:
        console.print(f" [bold yellow]{key}[/bold yellow] │ {label}")
    console.print("[bold cyan]──────────────────────────────────────[/bold cyan]")


def run_interactive_menu(config: ProjectConfig) -> None:
    log_header("🌌 Mind OS Management Console", "Build, test and run the Bare Metal OS")
    while True:
        print_menu()
        choice = Prompt.ask("\n[bold green]Choose an action[/bold green]", choices=["1", "2", "3", "4", "5", "6", "7", "8", "9", "0"], default="1")
        if choice == "0":
            log_info("Exiting. Goodbye!")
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
                letter = Prompt.ask("Drive letter (Enter — detect automatically)", default="").strip().upper()
                deploy_usb(config, letter or None)
