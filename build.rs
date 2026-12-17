use std::path::Path;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

#[path = "build_support/user_image.rs"]
mod user_image;

const RERUN_EXTRA: [&str; 4] = [
    "build.rs",
    "Cargo.toml",
    "build_support/user_image.rs",
    "user",
];

fn git_bytes(args: &[&str]) -> Option<Vec<u8>> {
    let output = Command::new("git").args(args).output().ok()?;
    if !output.status.success() {
        return None;
    }
    Some(output.stdout)
}

fn git_text(args: &[&str]) -> Option<String> {
    git_bytes(args).map(|bytes| String::from_utf8_lossy(&bytes).trim().to_string())
}

fn watch_paths() -> Vec<String> {
    let mut paths = Vec::new();
    if let Some(bytes) = git_bytes(&["ls-files", "-z", "--cached", "--others", "--exclude-standard"]) {
        for raw in bytes.split(|byte| *byte == 0) {
            if raw.is_empty() {
                continue;
            }
            paths.push(String::from_utf8_lossy(raw).into_owned());
        }
    }
    paths
}

fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { year + 1 } else { year };
    (year, month as u32, day as u32)
}

fn utc_timestamp() -> String {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    let days = (seconds / 86_400) as i64;
    let day_seconds = seconds % 86_400;
    let (year, month, day) = civil_from_days(days);
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}Z",
        year,
        month,
        day,
        day_seconds / 3_600,
        (day_seconds % 3_600) / 60
    )
}

fn build_user_programs(out_dir: &str) {
    let manifest_dir = std::env::var("CARGO_MANIFEST_DIR").expect("cargo provides CARGO_MANIFEST_DIR");
    let user_dir = Path::new(&manifest_dir).join("user");
    let target_dir = Path::new(&manifest_dir).join("target").join("user");
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| String::from("cargo"));
    let mut command = Command::new(cargo);
    command
        .current_dir(&user_dir)
        .arg("build")
        .arg("--release")
        .arg("--offline")
        .arg("--manifest-path")
        .arg("Cargo.toml")
        .arg("--target-dir")
        .arg(&target_dir);
    for name in [
        "RUSTFLAGS",
        "CARGO_ENCODED_RUSTFLAGS",
        "CARGO_BUILD_TARGET",
        "CARGO_TARGET_DIR",
        "CARGO_MAKEFLAGS",
        "MAKEFLAGS",
    ] {
        command.env_remove(name);
    }
    let output = command.output().expect("run cargo for user programs");
    if !output.status.success() {
        panic!(
            "user program build failed:\n{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
    for name in ["hello", "session", "init", "shell", "chat"] {
        let source = target_dir
            .join("x86_64-mindos-none")
            .join("release")
            .join(name);
        let destination = Path::new(out_dir).join(format!("{name}.elf"));
        std::fs::copy(&source, &destination)
            .unwrap_or_else(|error| panic!("copy {name}.elf: {error}"));
        let packaged = Path::new(&manifest_dir).join("target").join(format!("{name}.elf"));
        std::fs::copy(&source, &packaged)
            .unwrap_or_else(|error| panic!("copy packaged {name}.elf: {error}"));
    }
}

fn main() {
    println!("cargo:rerun-if-env-changed=MINDOS_USER_PROGRAM");
    let image = user_image::smoke_elf();
    let fault_image = user_image::fault_elf();
    let out_dir = std::env::var("OUT_DIR").expect("cargo provides OUT_DIR");
    build_user_programs(&out_dir);
    let user_elf = Path::new(&out_dir).join("smoke.elf");
    std::fs::write(&user_elf, &image).expect("write smoke.elf");
    let fault_elf = Path::new(&out_dir).join("fault.elf");
    std::fs::write(&fault_elf, &fault_image).expect("write fault.elf");
    let manifest_dir = std::env::var("CARGO_MANIFEST_DIR").expect("cargo provides CARGO_MANIFEST_DIR");
    let packaged = Path::new(&manifest_dir).join("target").join("smoke.elf");
    if let Some(parent) = packaged.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    std::fs::write(&packaged, &image).expect("write target/smoke.elf");
    let packaged_fault = Path::new(&manifest_dir).join("target").join("fault.elf");
    std::fs::write(&packaged_fault, &fault_image).expect("write target/fault.elf");

    let hash = git_text(&["rev-parse", "--short=7", "HEAD"]).unwrap_or_else(|| String::from("unknown"));
    let dirty = git_text(&["status", "--porcelain"])
        .map(|status| !status.is_empty())
        .unwrap_or(false);
    let suffix = if dirty { "-dirty" } else { "" };
    println!(
        "cargo:rustc-env=MINDOS_BUILD_STAMP={hash}{suffix} {}",
        utc_timestamp()
    );

    let mut watched = watch_paths();
    if watched.is_empty() {
        watched.push(String::from("src"));
    }
    for fallback in RERUN_EXTRA {
        if !watched.iter().any(|path| path == fallback) {
            watched.push(String::from(fallback));
        }
    }
    for path in watched {
        println!("cargo:rerun-if-changed={path}");
    }
    if let Some(git_dir) = git_text(&["rev-parse", "--absolute-git-dir"]) {
        for name in ["HEAD", "refs", "packed-refs"] {
            let path = Path::new(&git_dir).join(name);
            if path.exists() {
                println!("cargo:rerun-if-changed={}", path.display());
            }
        }
        if let Some(reference) = git_text(&["symbolic-ref", "-q", "HEAD"]) {
            let path = Path::new(&git_dir).join(reference);
            if path.exists() {
                println!("cargo:rerun-if-changed={}", path.display());
            }
        }
    }
}
