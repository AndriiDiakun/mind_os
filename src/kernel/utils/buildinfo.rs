pub const VERSION: &str = "0.1.0";

pub const STAMP: &str = match option_env!("MINDOS_BUILD_STAMP") {
    Some(stamp) => stamp,
    None => "unknown",
};

pub fn short_hash() -> &'static str {
    STAMP.split(' ').next().unwrap_or(STAMP)
}
