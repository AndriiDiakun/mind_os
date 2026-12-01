import argparse
import sys
from pathlib import Path

from scripts.logger import log_header
from scripts.sync_ui import perform_sync, run_interactive_menu

ROOT = Path(__file__).resolve().parent
DEFAULT_DESTINATION = ROOT.parent / "mind_os"


def main() -> None:
    parser = argparse.ArgumentParser(description="Mind OS public repository sync")
    parser.add_argument(
        "--destination",
        type=Path,
        default=None,
        help="Public repository directory (default: sibling mind_os)",
    )
    parser.add_argument("--dry-run", action="store_true", help="Show the plan and change nothing")
    parser.add_argument("--check", action="store_true", help="Exit with 1 when the public copy is not up to date")
    parser.add_argument("--verbose", action="store_true", help="List every affected path")
    parser.add_argument(
        "--force",
        action="store_true",
        help="Allow a destination that is missing or has no .git",
    )
    args = parser.parse_args()
    destination = args.destination or DEFAULT_DESTINATION
    if len(sys.argv) == 1:
        sys.exit(run_interactive_menu(ROOT, destination))
    log_header("🔁 Mind OS · Публікація", "Дзеркалювання приватного репо у публічну копію")
    sys.exit(
        perform_sync(
            ROOT,
            destination,
            dry_run=args.dry_run,
            check_only=args.check,
            verbose=args.verbose,
            force=args.force,
        )
    )


if __name__ == "__main__":
    main()
