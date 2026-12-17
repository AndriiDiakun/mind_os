use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use super::layout::LARGE_PAGE_SIZE;
use super::PagingSnapshot;
use crate::kernel::utils::i18n::{tr, Msg};
use crate::kernel::utils::math::format_size;

pub fn lines(snapshot: &PagingSnapshot) -> Vec<String> {
    if !snapshot.active {
        return vec![String::from(tr(Msg::PagingInactive))];
    }

    let mut lines = Vec::with_capacity(4);
    lines.push(format!(
        "{} {:#x} | {}",
        tr(Msg::PagingCr3),
        snapshot.cr3,
        tr(Msg::PagingTables)
    ));

    let mut identity = format!(
        "{} 0 .. {} | {}",
        tr(Msg::PagingIdentity),
        format_size(snapshot.identity_end),
        tr(Msg::PagingPages)
    );
    if snapshot.extra_pages > 0 {
        identity.push_str(&format!(
            " | {} {}",
            tr(Msg::PagingExtra),
            format_size(snapshot.extra_pages.saturating_mul(LARGE_PAGE_SIZE))
        ));
    }
    lines.push(identity);

    lines.push(format!(
        "{} | {} {}",
        if snapshot.nx {
            tr(Msg::PagingNxOn)
        } else {
            tr(Msg::PagingNxOff)
        },
        tr(Msg::PagingExec),
        snapshot.exec_regions
    ));

    lines.push(format!(
        "{} {} {}, {} {}, {} {}",
        tr(Msg::PagingFrames),
        snapshot.frames.allocated,
        tr(Msg::PagingAllocated),
        snapshot.frames.free,
        tr(Msg::PagingFree),
        snapshot.frames.total,
        tr(Msg::PagingTotal)
    ));
    lines
}
