import subprocess
from scripts.config import ProjectConfig
from scripts.logger import log_error, log_step, log_success


def ensure_uefi_target(config: ProjectConfig) -> bool:
    rustup = config.find_rustup()
    if not rustup:
        log_error("rustup is not installed.")
        return False
    log_step(f"Checking target platform {config.target_triple}")
    try:
        proc = subprocess.run(
            [str(rustup), "target", "add", config.target_triple],
            capture_output=True,
            text=True,
            check=False,
        )
        if proc.returncode == 0:
            log_success(f"Target platform {config.target_triple} is ready.")
            return True
        log_error(f"rustup failed: {proc.stderr.strip()}")
        return False
    except Exception as exc:
        log_error(f"Failed to run rustup: {exc}")
        return False


def build_project(config: ProjectConfig, release: bool = True) -> bool:
    cargo = config.find_cargo()
    if not cargo:
        log_error("cargo is not installed.")
        return False
    mode = "release" if release else "debug"
    log_step(f"Building mind_os ({mode}) for {config.target_triple}")
    cmd = [str(cargo), "build", "--target", config.target_triple]
    if release:
        cmd.append("--release")
    try:
        proc = subprocess.run(cmd, cwd=str(config.root_dir), check=False)
        if proc.returncode == 0:
            binary = config.efi_binary(release=release)
            if binary.is_file():
                log_success(f"Build succeeded: {binary} ({binary.stat().st_size} bytes)")
                return True
            log_error(f"Binary {binary} was not found after the build.")
            return False
        log_error(f"Build failed with exit code {proc.returncode}.")
        return False
    except Exception as exc:
        log_error(f"Failed to start compilation: {exc}")
        return False


def check_project(config: ProjectConfig) -> bool:
    cargo = config.find_cargo()
    if not cargo:
        log_error("cargo is not installed.")
        return False
    log_step(f"Checking code (cargo check) for {config.target_triple}")
    try:
        proc = subprocess.run(
            [str(cargo), "check", "--target", config.target_triple],
            cwd=str(config.root_dir),
            check=False,
        )
        if proc.returncode == 0:
            log_success("Code check passed with no errors.")
            return True
        log_error(f"Code check reported problems (exit code {proc.returncode}).")
        return False
    except Exception as exc:
        log_error(f"Failed to start cargo check: {exc}")
        return False


def clean_project(config: ProjectConfig) -> bool:
    cargo = config.find_cargo()
    if not cargo:
        log_error("cargo is not installed.")
        return False
    log_step("Cleaning build artifacts (cargo clean)")
    try:
        proc = subprocess.run([str(cargo), "clean"], cwd=str(config.root_dir), check=False)
        if proc.returncode == 0:
            log_success("target directory cleaned.")
            return True
        log_error(f"Clean failed (exit code {proc.returncode}).")
        return False
    except Exception as exc:
        log_error(f"Failed to run cargo clean: {exc}")
        return False
