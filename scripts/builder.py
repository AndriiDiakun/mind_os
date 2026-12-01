import subprocess
from scripts.config import ProjectConfig
from scripts.logger import log_error, log_step, log_success


def ensure_uefi_target(config: ProjectConfig) -> bool:
    rustup = config.find_rustup()
    if not rustup:
        log_error("rustup не знайдено в системі.")
        return False
    log_step(f"Перевірка цільової платформи {config.target_triple}")
    try:
        proc = subprocess.run(
            [str(rustup), "target", "add", config.target_triple],
            capture_output=True,
            text=True,
            check=False,
        )
        if proc.returncode == 0:
            log_success(f"Цільову платформу {config.target_triple} налаштовано.")
            return True
        log_error(f"Помилка rustup: {proc.stderr.strip()}")
        return False
    except Exception as exc:
        log_error(f"Не вдалося виконати rustup: {exc}")
        return False


def build_project(config: ProjectConfig, release: bool = True) -> bool:
    cargo = config.find_cargo()
    if not cargo:
        log_error("cargo не знайдено в системі.")
        return False
    mode = "release" if release else "debug"
    log_step(f"Компіляція mind_os ({mode}) під {config.target_triple}")
    cmd = [str(cargo), "build", "--target", config.target_triple]
    if release:
        cmd.append("--release")
    try:
        proc = subprocess.run(cmd, cwd=str(config.root_dir), check=False)
        if proc.returncode == 0:
            binary = config.efi_binary(release=release)
            if binary.is_file():
                log_success(f"Збірка успішна: {binary} ({binary.stat().st_size} байт)")
                return True
            log_error(f"Файл {binary} не знайдено після збірки.")
            return False
        log_error(f"Збірка завершилася з кодом помилки {proc.returncode}.")
        return False
    except Exception as exc:
        log_error(f"Помилка запуску компіляції: {exc}")
        return False


def check_project(config: ProjectConfig) -> bool:
    cargo = config.find_cargo()
    if not cargo:
        log_error("cargo не знайдено в системі.")
        return False
    log_step(f"Перевірка коду (cargo check) під {config.target_triple}")
    try:
        proc = subprocess.run(
            [str(cargo), "check", "--target", config.target_triple],
            cwd=str(config.root_dir),
            check=False,
        )
        if proc.returncode == 0:
            log_success("Перевірку коду успішно пройдено, помилок немає.")
            return True
        log_error(f"Перевірка виявила проблеми (код {proc.returncode}).")
        return False
    except Exception as exc:
        log_error(f"Помилка запуску cargo check: {exc}")
        return False


def clean_project(config: ProjectConfig) -> bool:
    cargo = config.find_cargo()
    if not cargo:
        log_error("cargo не знайдено в системі.")
        return False
    log_step("Очищення артефактів збірки (cargo clean)")
    try:
        proc = subprocess.run([str(cargo), "clean"], cwd=str(config.root_dir), check=False)
        if proc.returncode == 0:
            log_success("Каталог target успішно очищено.")
            return True
        log_error(f"Помилка при очищенні (код {proc.returncode}).")
        return False
    except Exception as exc:
        log_error(f"Помилка виклику cargo clean: {exc}")
        return False
