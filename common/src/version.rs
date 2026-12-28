extern crate alloc;

use alloc::format;
use alloc::string::String;

pub const BUILD_STAMP: &str = match option_env!("MINDOS_BUILD_STAMP") {
    Some(stamp) => stamp,
    None => "unknown",
};

pub fn label(app: &str, version: &str) -> String {
    format!("{app} {version} ({BUILD_STAMP})")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn label_carries_the_app_version_and_stamp() {
        let text = label("chat", "7.8.9");
        assert_eq!(text, format!("chat 7.8.9 ({BUILD_STAMP})"));
    }
}
