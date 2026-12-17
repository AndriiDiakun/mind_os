use alloc::string::String;
use alloc::vec::Vec;

use mindos_common::lm::{Scan, Summary};

use crate::kernel::utils::i18n::current_lang;

pub fn summary_lines(summary: &Summary) -> Vec<String> {
    mindos_common::lm::summary_lines(current_lang(), summary)
}

pub fn scan_lines(scan: &Scan) -> Vec<String> {
    mindos_common::lm::scan_lines(current_lang(), scan)
}
