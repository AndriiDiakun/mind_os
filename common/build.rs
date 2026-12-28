#[path = "../build_support/build_stamp.rs"]
mod build_stamp;

fn main() {
    println!("cargo:rerun-if-env-changed=MINDOS_BUILD_STAMP");
    println!("cargo:rerun-if-changed=../build_support/build_stamp.rs");
    let stamp = std::env::var("MINDOS_BUILD_STAMP")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .unwrap_or_else(build_stamp::current);
    println!("cargo:rustc-env=MINDOS_BUILD_STAMP={stamp}");
}
