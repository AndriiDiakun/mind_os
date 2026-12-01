import argparse
import sys
from scripts.builder import build_project, check_project, clean_project, ensure_uefi_target
from scripts.config import get_default_config
from scripts.menu import run_interactive_menu, show_diagnostics
from scripts.packager import deploy_usb, package_all
from scripts.runner import launch_qemu, prepare_boot_disk, run_system_test


def main() -> None:
    parser = argparse.ArgumentParser(description="mind_os Build & Test Manager")
    parser.add_argument("--build", action="store_true", help="Build the release bare-metal binary")
    parser.add_argument("--run", action="store_true", help="Build and launch in QEMU")
    parser.add_argument("--check", action="store_true", help="Run cargo check")
    parser.add_argument("--test", action="store_true", help="Run automated headless QEMU boot test")
    parser.add_argument("--dist", action="store_true", help="Package USB distribution into dist/ (folder + Rufus-ready image)")
    parser.add_argument("--usb", nargs="?", const="", default=None, metavar="LETTER",
                        help="Build and copy BOOTX64.EFI onto a FAT32 USB stick (auto-detect, or pass a drive letter)")
    parser.add_argument("--clean", action="store_true", help="Clean cargo build artifacts")
    parser.add_argument("--status", action="store_true", help="Display environment diagnostics")
    args = parser.parse_args()

    config = get_default_config()

    if args.status:
        show_diagnostics(config)
    elif args.clean:
        clean_project(config)
    elif args.check:
        check_project(config)
    elif args.build:
        if ensure_uefi_target(config):
            build_project(config, release=True)
    elif args.dist:
        if ensure_uefi_target(config) and build_project(config, release=True):
            sys.exit(0 if package_all(config, release=True) else 1)
    elif args.usb is not None:
        letter = args.usb or None
        if ensure_uefi_target(config) and build_project(config, release=True):
            sys.exit(0 if deploy_usb(config, letter) else 1)
    elif args.test:
        if ensure_uefi_target(config) and build_project(config, release=True):
            success = run_system_test(config)
            sys.exit(0 if success else 1)
    elif args.run:
        if ensure_uefi_target(config) and build_project(config, release=True) and prepare_boot_disk(config, release=True):
            launch_qemu(config, release=True)
    else:
        run_interactive_menu(config)


if __name__ == "__main__":
    main()
