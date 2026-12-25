#[cfg(test)]
extern crate alloc;

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

const HEADER_LENGTH: usize = 36;

const ROOT_CHAR: u8 = 0x5C;
const PARENT_CHAR: u8 = 0x5E;
const DUAL_NAME_PREFIX: u8 = 0x2E;
const MULTI_NAME_PREFIX: u8 = 0x2F;
const NULL_NAME: u8 = 0x00;

const NAME_OP: u8 = 0x08;
const SCOPE_OP: u8 = 0x10;
const METHOD_OP: u8 = 0x14;
const EXTERNAL_OP: u8 = 0x15;
const ALIAS_OP: u8 = 0x06;
const IF_OP: u8 = 0xA0;
const ELSE_OP: u8 = 0xA1;
const WHILE_OP: u8 = 0xA2;
const NOOP_OP: u8 = 0xA3;

const ZERO_OP: u8 = 0x00;
const ONE_OP: u8 = 0x01;
const BYTE_PREFIX: u8 = 0x0A;
const WORD_PREFIX: u8 = 0x0B;
const DWORD_PREFIX: u8 = 0x0C;
const STRING_PREFIX: u8 = 0x0D;
const QWORD_PREFIX: u8 = 0x0E;
const BUFFER_OP: u8 = 0x11;
const PACKAGE_OP: u8 = 0x12;
const VAR_PACKAGE_OP: u8 = 0x13;
const ONES_OP: u8 = 0xFF;

const EXT_OP: u8 = 0x5B;
const EXT_MUTEX_OP: u8 = 0x01;
const EXT_EVENT_OP: u8 = 0x02;
const EXT_REVISION_OP: u8 = 0x30;
const EXT_DEBUG_OP: u8 = 0x31;
const EXT_OP_REGION_OP: u8 = 0x80;
const EXT_FIELD_OP: u8 = 0x81;
const EXT_DEVICE_OP: u8 = 0x82;
const EXT_PROCESSOR_OP: u8 = 0x83;
const EXT_POWER_RES_OP: u8 = 0x84;
const EXT_THERMAL_ZONE_OP: u8 = 0x85;
const EXT_INDEX_FIELD_OP: u8 = 0x86;
const EXT_BANK_FIELD_OP: u8 = 0x87;
const EXT_DATA_REGION_OP: u8 = 0x88;

const MAX_PACKAGE_DEPTH: u8 = 4;
const MAX_PACKAGE_ELEMENTS: usize = 32;
const MAX_AML_DEPTH: u8 = 64;

pub struct Node {
    pub path: String,
    pub adr: Option<u64>,
    pub hid: Option<String>,
    pub cid: Vec<String>,
    pub crs: Option<Vec<u8>>,
    pub crs_method: bool,
}

impl Node {
    fn new(path: String) -> Self {
        Self {
            path,
            adr: None,
            hid: None,
            cid: Vec::new(),
            crs: None,
            crs_method: false,
        }
    }

    pub fn has_id(&self, id: &str) -> bool {
        self.hid.as_deref() == Some(id) || self.cid.iter().any(|item| item == id)
    }
}

pub struct DeviceSpan {
    pub block: usize,
    pub start: usize,
    pub end: usize,
    pub path: String,
}

pub struct MethodSpan {
    pub block: usize,
    pub start: usize,
    pub end: usize,
    pub path: String,
}

pub struct Namespace {
    nodes: Vec<Node>,
    spans: Vec<DeviceSpan>,
    methods: Vec<MethodSpan>,
    sleep_types: Option<(u64, u64)>,
    block: usize,
}

impl Namespace {
    pub fn new() -> Self {
        Self {
            nodes: Vec::new(),
            spans: Vec::new(),
            methods: Vec::new(),
            sleep_types: None,
            block: 0,
        }
    }

    pub fn sleep_types(&self) -> Option<(u64, u64)> {
        self.sleep_types
    }

    pub fn parse_block(&mut self, block: usize, bytes: &[u8]) {
        if bytes.len() <= HEADER_LENGTH {
            return;
        }
        self.block = block;
        let end = bytes.len();
        let mut scope = Vec::new();
        self.parse_terms(bytes, HEADER_LENGTH, end, &mut scope, None, 0);
    }

    pub fn find(&self, path: &str) -> Option<&Node> {
        self.nodes.iter().find(|node| node.path == path)
    }

    pub fn nodes(&self) -> &[Node] {
        &self.nodes
    }

    pub fn device_at(&self, block: usize, offset: usize) -> Option<&DeviceSpan> {
        self.spans
            .iter()
            .filter(|span| span.block == block && offset >= span.start && offset < span.end)
            .max_by_key(|span| span.start)
    }

    pub fn method_at(&self, block: usize, offset: usize) -> Option<&MethodSpan> {
        self.methods
            .iter()
            .filter(|span| span.block == block && offset >= span.start && offset < span.end)
            .max_by_key(|span| span.start)
    }

    pub fn nearest_with_adr(&self, path: &str) -> Option<&Node> {
        let mut current = parent_path(path);
        while let Some(candidate) = current {
            if let Some(node) = self.find(candidate) {
                if node.adr.is_some() {
                    return Some(node);
                }
            }
            current = parent_path(candidate);
        }
        None
    }

    fn node_index(&mut self, segments: &[String]) -> usize {
        let path = path_of(segments);
        if let Some(index) = self.nodes.iter().position(|node| node.path == path) {
            return index;
        }
        self.nodes.push(Node::new(path));
        self.nodes.len() - 1
    }

    fn attach(&mut self, index: usize, name: &str, data: Data) {
        match name {
            "_ADR" => {
                if let Data::Integer(value) = data {
                    self.nodes[index].adr = Some(value);
                }
            }
            "_HID" => {
                let mut ids = Vec::new();
                collect_ids(data, &mut ids);
                if let Some(first) = ids.into_iter().next() {
                    self.nodes[index].hid = Some(first);
                }
            }
            "_CID" => {
                let mut ids = Vec::new();
                collect_ids(data, &mut ids);
                for id in ids {
                    if !self.nodes[index].cid.contains(&id) {
                        self.nodes[index].cid.push(id);
                    }
                }
            }
            "_CRS" => match data {
                Data::Buffer(bytes) => self.nodes[index].crs = Some(bytes),
                _ => self.nodes[index].crs_method = true,
            },
            _ => {}
        }
    }

    fn parse_terms(
        &mut self,
        bytes: &[u8],
        mut offset: usize,
        end: usize,
        scope: &mut Vec<String>,
        node: Option<usize>,
        depth: u8,
    ) {
        if depth > MAX_AML_DEPTH {
            return;
        }
        while offset < end {
            let Some(&opcode) = bytes.get(offset) else {
                return;
            };
            match opcode {
                NAME_OP => {
                    let Some((name, after_name)) = name_string(bytes, offset + 1) else {
                        offset += 1;
                        continue;
                    };
                    let Some((data, next)) = read_data(bytes, after_name, end, 0) else {
                        offset += 1;
                        continue;
                    };
                    if name
                        .segments
                        .last()
                        .is_some_and(|segment| segment.trim_end_matches('_') == "_S5")
                    {
                        if let Data::Package(items) = &data {
                            let mut values = items.iter().filter_map(|item| match item {
                                Data::Integer(value) => Some(*value),
                                _ => None,
                            });
                            if let (Some(first), Some(second)) = (values.next(), values.next()) {
                                self.sleep_types = Some((first, second));
                            }
                        }
                    }
                    if let Some(index) = node {
                        if name.segments.len() == 1 {
                            self.attach(index, &name.segments[0], data);
                        }
                    }
                    offset = next;
                }
                SCOPE_OP => {
                    let Some((pkg_end, body)) = pkg_length(bytes, offset + 1) else {
                        offset += 1;
                        continue;
                    };
                    let Some((name, after_name)) = name_string(bytes, body) else {
                        offset += 1;
                        continue;
                    };
                    let segments = resolve(scope, &name);
                    let index = self.node_index(&segments);
                    let mut child = segments;
                    self.parse_terms(
                        bytes,
                        after_name,
                        pkg_end.min(end),
                        &mut child,
                        Some(index),
                        depth.saturating_add(1),
                    );
                    offset = pkg_end;
                }
                METHOD_OP => {
                    let Some((pkg_end, body)) = pkg_length(bytes, offset + 1) else {
                        offset += 1;
                        continue;
                    };
                    let body_end = pkg_end.min(end);
                    if let Some((name, after_name)) = name_string(bytes, body) {
                        if name.segments.len() == 1 {
                            let mut segments = scope.clone();
                            segments.push(name.segments[0].clone());
                            self.methods.push(MethodSpan {
                                block: self.block,
                                start: after_name,
                                end: body_end,
                                path: path_of(&segments),
                            });
                            if name.segments[0] == "_CRS" {
                                if let Some(index) = node {
                                    self.nodes[index].crs_method = true;
                                }
                            }
                        }
                    }
                    offset = pkg_end;
                }
                EXTERNAL_OP => {
                    let Some((_, after_name)) = name_string(bytes, offset + 1) else {
                        offset += 1;
                        continue;
                    };
                    offset = after_name + 2;
                }
                ALIAS_OP => {
                    let Some((_, after_first)) = name_string(bytes, offset + 1) else {
                        offset += 1;
                        continue;
                    };
                    let Some((_, after_second)) = name_string(bytes, after_first) else {
                        offset += 1;
                        continue;
                    };
                    offset = after_second;
                }
                IF_OP | ELSE_OP | WHILE_OP => {
                    let Some((pkg_end, body)) = pkg_length(bytes, offset + 1) else {
                        offset += 1;
                        continue;
                    };
                    let pkg_end = pkg_end.min(end);
                    self.parse_terms(
                        bytes,
                        body,
                        pkg_end,
                        scope,
                        node,
                        depth.saturating_add(1),
                    );
                    offset = pkg_end;
                }
                NOOP_OP | ZERO_OP | ONE_OP | ONES_OP => offset += 1,
                BYTE_PREFIX => offset += 2,
                WORD_PREFIX => offset += 3,
                DWORD_PREFIX => offset += 5,
                QWORD_PREFIX => offset += 9,
                STRING_PREFIX => match read_data(bytes, offset, end, 0) {
                    Some((_, next)) => offset = next,
                    None => offset += 1,
                },
                EXT_OP => match self.parse_extended(bytes, offset, end, scope, depth) {
                    Some(next) if next > offset => offset = next,
                    _ => offset += 1,
                },
                _ => offset += 1,
            }
        }
    }

    fn parse_extended(
        &mut self,
        bytes: &[u8],
        offset: usize,
        end: usize,
        scope: &mut Vec<String>,
        depth: u8,
    ) -> Option<usize> {
        let extended = *bytes.get(offset + 1)?;
        match extended {
            EXT_DEVICE_OP => {
                let (pkg_end, body) = pkg_length(bytes, offset + 2)?;
                let (name, after_name) = name_string(bytes, body)?;
                let segments = resolve(scope, &name);
                let index = self.node_index(&segments);
                self.spans.push(DeviceSpan {
                    block: self.block,
                    start: after_name,
                    end: pkg_end.min(end),
                    path: path_of(&segments),
                });
                let mut child = segments;
                self.parse_terms(
                    bytes,
                    after_name,
                    pkg_end.min(end),
                    &mut child,
                    Some(index),
                    depth.saturating_add(1),
                );
                Some(pkg_end)
            }
            EXT_OP_REGION_OP => {
                let (_, after_name) = name_string(bytes, offset + 2)?;
                let (_, after_offset) = read_data(bytes, after_name + 1, end, 0)?;
                let (_, after_length) = read_data(bytes, after_offset, end, 0)?;
                Some(after_length)
            }
            EXT_MUTEX_OP => {
                let (_, after_name) = name_string(bytes, offset + 2)?;
                Some(after_name + 1)
            }
            EXT_EVENT_OP => {
                let (_, after_name) = name_string(bytes, offset + 2)?;
                Some(after_name)
            }
            EXT_FIELD_OP
            | EXT_PROCESSOR_OP
            | EXT_POWER_RES_OP
            | EXT_THERMAL_ZONE_OP
            | EXT_INDEX_FIELD_OP
            | EXT_BANK_FIELD_OP => {
                let (pkg_end, _) = pkg_length(bytes, offset + 2)?;
                Some(pkg_end)
            }
            EXT_DATA_REGION_OP => {
                let (_, after_name) = name_string(bytes, offset + 2)?;
                let (_, after_signature) = read_data(bytes, after_name, end, 0)?;
                let (_, after_oem) = read_data(bytes, after_signature, end, 0)?;
                let (_, after_table) = read_data(bytes, after_oem, end, 0)?;
                Some(after_table)
            }
            _ => None,
        }
    }
}

struct NameRef {
    absolute: bool,
    parents: usize,
    segments: Vec<String>,
}

enum Data {
    Integer(u64),
    String(String),
    Buffer(Vec<u8>),
    Package(Vec<Data>),
    Other,
}

pub fn parent_path(path: &str) -> Option<&str> {
    let trimmed = path.strip_prefix('\\').unwrap_or(path);
    let index = trimmed.rfind('.')?;
    let offset = path.len() - trimmed.len();
    Some(&path[..offset + index])
}

pub fn normalise_path(path: &str) -> String {
    let trimmed = path.strip_prefix('\\').unwrap_or(path);
    let mut text = String::from("\\");
    for (index, segment) in trimmed.split('.').enumerate() {
        if index > 0 {
            text.push('.');
        }
        let core = segment.trim_end_matches('_');
        if core.is_empty() {
            text.push('_');
        } else {
            text.push_str(core);
        }
    }
    text
}

pub fn path_eq(left: &str, right: &str) -> bool {
    normalise_path(left) == normalise_path(right)
}

fn pkg_length(bytes: &[u8], offset: usize) -> Option<(usize, usize)> {
    let lead = *bytes.get(offset)?;
    let extra = (lead >> 6) as usize;
    let mut value = (lead & 0x3F) as usize;
    let mut cursor = offset + 1;
    match extra {
        0 => {}
        1 => {
            value = (value & 0x0F) | ((*bytes.get(cursor)? as usize) << 4);
            cursor += 1;
        }
        2 => {
            value = (value & 0x0F)
                | ((*bytes.get(cursor)? as usize) << 4)
                | ((*bytes.get(cursor + 1)? as usize) << 12);
            cursor += 2;
        }
        3 => {
            value = (value & 0x0F)
                | ((*bytes.get(cursor)? as usize) << 4)
                | ((*bytes.get(cursor + 1)? as usize) << 12)
                | ((*bytes.get(cursor + 2)? as usize) << 20);
            cursor += 3;
        }
        _ => return None,
    }
    Some((offset.checked_add(value)?, cursor))
}

fn name_string(bytes: &[u8], offset: usize) -> Option<(NameRef, usize)> {
    let mut cursor = offset;
    let mut absolute = false;
    let mut parents = 0usize;
    loop {
        match *bytes.get(cursor)? {
            ROOT_CHAR => {
                absolute = true;
                cursor += 1;
                break;
            }
            PARENT_CHAR => {
                parents += 1;
                cursor += 1;
            }
            _ => break,
        }
    }
    let prefix = *bytes.get(cursor)?;
    let mut segments = Vec::new();
    match prefix {
        NULL_NAME => cursor += 1,
        DUAL_NAME_PREFIX => {
            cursor += 1;
            segments.push(name_segment(bytes, cursor)?);
            cursor += 4;
            segments.push(name_segment(bytes, cursor)?);
            cursor += 4;
        }
        MULTI_NAME_PREFIX => {
            cursor += 1;
            let count = *bytes.get(cursor)? as usize;
            cursor += 1;
            for _ in 0..count {
                segments.push(name_segment(bytes, cursor)?);
                cursor += 4;
            }
        }
        _ => {
            segments.push(name_segment(bytes, cursor)?);
            cursor += 4;
        }
    }
    Some((
        NameRef {
            absolute,
            parents,
            segments,
        },
        cursor,
    ))
}

fn name_segment(bytes: &[u8], offset: usize) -> Option<String> {
    let raw = bytes.get(offset..offset + 4)?;
    if !raw.iter().all(|byte| valid_name_byte(*byte)) {
        return None;
    }
    Some(String::from_utf8(raw.to_vec()).ok()?)
}

fn valid_name_byte(byte: u8) -> bool {
    byte.is_ascii_uppercase() || byte.is_ascii_digit() || byte == b'_'
}

fn resolve(scope: &[String], name: &NameRef) -> Vec<String> {
    let mut segments = if name.absolute {
        Vec::new()
    } else {
        scope.to_vec()
    };
    for _ in 0..name.parents {
        segments.pop();
    }
    segments.extend(name.segments.iter().cloned());
    segments
}

fn path_of(segments: &[String]) -> String {
    let mut path = String::from("\\");
    for (index, segment) in segments.iter().enumerate() {
        if index > 0 {
            path.push('.');
        }
        path.push_str(segment);
    }
    path
}

fn read_data(bytes: &[u8], offset: usize, end: usize, depth: u8) -> Option<(Data, usize)> {
    let opcode = *bytes.get(offset)?;
    match opcode {
        ZERO_OP => Some((Data::Integer(0), offset + 1)),
        ONE_OP => Some((Data::Integer(1), offset + 1)),
        ONES_OP => Some((Data::Integer(u64::MAX), offset + 1)),
        BYTE_PREFIX => Some((Data::Integer(*bytes.get(offset + 1)? as u64), offset + 2)),
        WORD_PREFIX => {
            let value = u16::from_le_bytes([*bytes.get(offset + 1)?, *bytes.get(offset + 2)?]);
            Some((Data::Integer(u64::from(value)), offset + 3))
        }
        DWORD_PREFIX => {
            let value = u32::from_le_bytes([
                *bytes.get(offset + 1)?,
                *bytes.get(offset + 2)?,
                *bytes.get(offset + 3)?,
                *bytes.get(offset + 4)?,
            ]);
            Some((Data::Integer(u64::from(value)), offset + 5))
        }
        QWORD_PREFIX => {
            let value = u64::from_le_bytes([
                *bytes.get(offset + 1)?,
                *bytes.get(offset + 2)?,
                *bytes.get(offset + 3)?,
                *bytes.get(offset + 4)?,
                *bytes.get(offset + 5)?,
                *bytes.get(offset + 6)?,
                *bytes.get(offset + 7)?,
                *bytes.get(offset + 8)?,
            ]);
            Some((Data::Integer(value), offset + 9))
        }
        STRING_PREFIX => {
            let start = offset + 1;
            let mut cursor = start;
            while cursor < end && *bytes.get(cursor)? != 0 {
                cursor += 1;
            }
            let text = core::str::from_utf8(&bytes[start..cursor]).ok()?;
            Some((Data::String(String::from(text)), cursor + 1))
        }
        BUFFER_OP => {
            let (pkg_end, body) = pkg_length(bytes, offset + 1)?;
            let pkg_end = pkg_end.min(end);
            if depth >= MAX_PACKAGE_DEPTH || body > pkg_end {
                return Some((Data::Other, pkg_end));
            }
            let (size, data_start) = read_data(bytes, body, pkg_end, depth + 1)?;
            if data_start > pkg_end {
                return Some((Data::Other, pkg_end));
            }
            let size = match size {
                Data::Integer(value) => value as usize,
                _ => pkg_end.saturating_sub(data_start),
            };
            let data_end = data_start.saturating_add(size).min(pkg_end);
            let value = bytes.get(data_start..data_end)?.to_vec();
            Some((Data::Buffer(value), pkg_end))
        }
        PACKAGE_OP | VAR_PACKAGE_OP => {
            let (pkg_end, body) = pkg_length(bytes, offset + 1)?;
            let pkg_end = pkg_end.min(end);
            if depth >= MAX_PACKAGE_DEPTH {
                return Some((Data::Other, pkg_end));
            }
            let count = *bytes.get(body)? as usize;
            let mut cursor = body + 1;
            if opcode == VAR_PACKAGE_OP {
                let (_, after_name) = name_string(bytes, cursor)?;
                cursor = after_name;
            }
            let mut items = Vec::new();
            for _ in 0..count.min(MAX_PACKAGE_ELEMENTS) {
                if cursor >= pkg_end {
                    break;
                }
                let Some((item, next)) = read_data(bytes, cursor, pkg_end, depth + 1) else {
                    break;
                };
                items.push(item);
                cursor = next;
            }
            Some((Data::Package(items), pkg_end))
        }
        EXT_OP => match *bytes.get(offset + 1)? {
            EXT_REVISION_OP => Some((Data::Integer(2), offset + 2)),
            EXT_DEBUG_OP => Some((Data::Other, offset + 2)),
            _ => None,
        },
        _ => {
            let (_, next) = name_string(bytes, offset)?;
            Some((Data::Other, next))
        }
    }
}

fn collect_ids(data: Data, out: &mut Vec<String>) {
    match data {
        Data::String(text) => out.push(text),
        Data::Integer(value) => out.push(eisa_id(value as u32)),
        Data::Package(items) => {
            for item in items {
                collect_ids(item, out);
            }
        }
        Data::Buffer(_) | Data::Other => {}
    }
}

fn eisa_id(value: u32) -> String {
    let vendor = (value >> 16) as u16;
    let product = (value & 0xFFFF) as u16;
    let mut text = String::new();
    for shift in [10u16, 5, 0] {
        let letter = ((vendor >> shift) & 0x1F) as u8;
        if letter != 0 {
            text.push((b'A' + letter - 1) as char);
        }
    }
    text.push_str(&format!("{:04X}", product));
    text
}

pub fn memory_ranges(resources: &[u8]) -> Vec<(u64, u64)> {
    let mut ranges = Vec::new();
    let mut offset = 0usize;
    while offset + 3 <= resources.len() {
        let tag = resources[offset];
        if tag & 0x80 == 0 {
            offset += (tag & 0x07) as usize + 1;
            continue;
        }
        let length = u16::from_le_bytes([resources[offset + 1], resources[offset + 2]]) as usize;
        let total = 3usize.saturating_add(length);
        if length < 1 || offset + total > resources.len() {
            break;
        }
        let descriptor = &resources[offset..offset + total];
        match tag {
            0x86 => {
                if descriptor.len() >= 12 {
                    let base = read_u32(descriptor, 4);
                    let size = read_u32(descriptor, 8);
                    push_range(&mut ranges, base, size);
                }
            }
            0x87 => {
                if descriptor.len() >= 22 && descriptor[3] == 0 {
                    let base = read_u32(descriptor, 6);
                    let size = read_u32(descriptor, 18);
                    push_range(&mut ranges, base, size);
                }
            }
            0x88 => {
                if descriptor.len() >= 14 && descriptor[3] == 0 {
                    let base = read_u16(descriptor, 6) as u64;
                    let size = read_u16(descriptor, 12) as u64;
                    push_range(&mut ranges, base, size);
                }
            }
            0x8A => {
                if descriptor.len() >= 38 && descriptor[3] == 0 {
                    let base = read_u64(descriptor, 6);
                    let size = read_u64(descriptor, 30);
                    push_range(&mut ranges, base, size);
                }
            }
            _ => {}
        }
        offset += total;
    }
    ranges
}

fn push_range(ranges: &mut Vec<(u64, u64)>, base: u64, size: u64) {
    if base != 0 && size != 0 && !ranges.contains(&(base, size)) {
        ranges.push((base, size));
    }
}

fn read_u16(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes([bytes[offset], bytes[offset + 1]])
}

fn read_u32(bytes: &[u8], offset: usize) -> u64 {
    u64::from(u32::from_le_bytes([
        bytes[offset],
        bytes[offset + 1],
        bytes[offset + 2],
        bytes[offset + 3],
    ]))
}

fn read_u64(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes([
        bytes[offset],
        bytes[offset + 1],
        bytes[offset + 2],
        bytes[offset + 3],
        bytes[offset + 4],
        bytes[offset + 5],
        bytes[offset + 6],
        bytes[offset + 7],
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pkglen(payload: usize) -> Vec<u8> {
        let value = payload + 1;
        if value <= 0x3F {
            return vec![value as u8];
        }
        let two = payload + 2;
        if two <= 0xFFF {
            return vec![0x40 | (two & 0x0F) as u8, (two >> 4) as u8];
        }
        let three = payload + 3;
        assert!(three <= 0xFFFFF);
        vec![
            0x80 | (three & 0x0F) as u8,
            ((three >> 4) & 0xFF) as u8,
            ((three >> 12) & 0xFF) as u8,
        ]
    }

    fn absolute(segments: &[&str]) -> Vec<u8> {
        let mut out = vec![ROOT_CHAR];
        if segments.len() == 1 {
            out.extend_from_slice(segments[0].as_bytes());
            return out;
        }
        out.push(MULTI_NAME_PREFIX);
        out.push(segments.len() as u8);
        for segment in segments {
            out.extend_from_slice(segment.as_bytes());
        }
        out
    }

    fn name(path: &[&str], data: &[u8]) -> Vec<u8> {
        let mut out = vec![NAME_OP];
        out.extend(absolute(path));
        out.extend_from_slice(data);
        out
    }

    fn device(name_bytes: &[u8], body: &[u8]) -> Vec<u8> {
        let mut payload = name_bytes.to_vec();
        payload.extend_from_slice(body);
        let mut out = vec![EXT_OP, EXT_DEVICE_OP];
        out.extend(pkglen(payload.len()));
        out.extend(payload);
        out
    }

    fn scope(name_bytes: &[u8], body: &[u8]) -> Vec<u8> {
        let mut payload = name_bytes.to_vec();
        payload.extend_from_slice(body);
        let mut out = vec![SCOPE_OP];
        out.extend(pkglen(payload.len()));
        out.extend(payload);
        out
    }

    fn method(name_bytes: &[u8], body: &[u8]) -> Vec<u8> {
        let mut payload = name_bytes.to_vec();
        payload.push(0);
        payload.extend_from_slice(body);
        let mut out = vec![METHOD_OP];
        out.extend(pkglen(payload.len()));
        out.extend(payload);
        out
    }

    fn single(segment: &str) -> Vec<u8> {
        segment.as_bytes().to_vec()
    }

    fn dword(value: u32) -> Vec<u8> {
        let mut out = vec![DWORD_PREFIX];
        out.extend_from_slice(&value.to_le_bytes());
        out
    }

    fn string(value: &str) -> Vec<u8> {
        let mut out = vec![STRING_PREFIX];
        out.extend_from_slice(value.as_bytes());
        out.push(0);
        out
    }

    fn buffer(data: &[u8]) -> Vec<u8> {
        let mut payload = vec![WORD_PREFIX];
        payload.extend_from_slice(&(data.len() as u16).to_le_bytes());
        payload.extend_from_slice(data);
        let mut out = vec![BUFFER_OP];
        out.extend(pkglen(payload.len()));
        out.extend(payload);
        out
    }

    fn package(items: &[Vec<u8>]) -> Vec<u8> {
        let mut payload = vec![items.len() as u8];
        for item in items {
            payload.extend_from_slice(item);
        }
        let mut out = vec![PACKAGE_OP];
        out.extend(pkglen(payload.len()));
        out.extend(payload);
        out
    }

    fn header() -> Vec<u8> {
        let mut out = vec![0u8; HEADER_LENGTH];
        out[0..4].copy_from_slice(b"DSDT");
        out
    }

    fn parse_tree(body: &[u8]) -> Namespace {
        let mut bytes = header();
        bytes.extend_from_slice(body);
        let mut namespace = Namespace::new();
        namespace.parse_block(0, &bytes);
        namespace
    }

    fn position(haystack: &[u8], needle: &[u8]) -> Option<usize> {
        haystack
            .windows(needle.len())
            .position(|window| window == needle)
    }

    #[test]
    fn finds_device_under_nested_scopes() {
        let inner = device(
            &single("I2C1"),
            &name(&["_ADR"], &dword(0x0015_0001)),
        );
        let pci0 = device(&single("PCI0"), &inner);
        let tree = scope(&absolute(&["_SB_"]), &pci0);
        let namespace = parse_tree(&tree);
        let node = namespace
            .find("\\_SB_.PCI0.I2C1")
            .expect("controller node");
        assert_eq!(node.adr, Some(0x0015_0001));
    }

    #[test]
    fn decodes_eisa_hid() {
        let mut hid = vec![DWORD_PREFIX];
        hid.extend_from_slice(&0x41D0_0C50u32.to_le_bytes());
        let tree = device(&single("TPD0"), &name(&["_HID"], &hid));
        let namespace = parse_tree(&tree);
        let node = namespace.find("\\TPD0").expect("device");
        assert_eq!(node.hid.as_deref(), Some("PNP0C50"));
        assert!(node.has_id("PNP0C50"));
    }

    #[test]
    fn decodes_cid_package() {
        let ids = package(&[string("PNP0C50"), string("ELAN1200")]);
        let tree = device(&single("TPD0"), &name(&["_CID"], &ids));
        let namespace = parse_tree(&tree);
        let node = namespace.find("\\TPD0").expect("device");
        assert_eq!(node.cid.len(), 2);
        assert!(node.has_id("PNP0C50"));
        assert!(node.has_id("ELAN1200"));
    }

    #[test]
    fn captures_crs_buffer() {
        let payload = [0x8E, 0x03, 0x00, 0xAA];
        let tree = device(&single("TPD0"), &name(&["_CRS"], &buffer(&payload)));
        let namespace = parse_tree(&tree);
        let node = namespace.find("\\TPD0").expect("device");
        assert_eq!(node.crs.as_deref(), Some(&payload[..]));
        assert!(!node.crs_method);
    }

    #[test]
    fn marks_crs_method() {
        let mut body = vec![0xA4];
        body.extend(buffer(&[0x01]));
        let mut method = vec![METHOD_OP];
        let mut payload = single("_CRS");
        payload.push(0);
        payload.extend(body);
        method.extend(pkglen(payload.len()));
        method.extend(payload);
        let tree = device(&single("TPD0"), &method);
        let namespace = parse_tree(&tree);
        let node = namespace.find("\\TPD0").expect("device");
        assert!(node.crs.is_none());
        assert!(node.crs_method);
    }

    #[test]
    fn rejects_reversed_buffer_bounds() {
        let mut bytes = header();
        bytes.extend_from_slice(&[NAME_OP, ROOT_CHAR, b'A', b'B', b'C', b'D', BUFFER_OP, 0x00, STRING_PREFIX]);
        let mut namespace = Namespace::new();
        namespace.parse_block(0, &bytes);
    }

    #[test]
    fn caps_deep_scope_and_buffer_nesting() {
        let mut body = name(&["_ADR"], &dword(0x0015_0000));
        for _ in 0..256 {
            body = scope(&absolute(&["_SB_"]), &body);
        }
        let namespace = parse_tree(&body);
        assert!(namespace.find("\\_SB_").is_some());

        let mut nested = vec![ZERO_OP];
        for _ in 0..4096 {
            let mut wrapped = vec![BUFFER_OP];
            let payload = nested;
            wrapped.extend(pkglen(payload.len()));
            wrapped.extend_from_slice(&payload);
            nested = wrapped;
        }
        let tree = name(&["_CRS"], &nested);
        let mut bytes = header();
        bytes.extend_from_slice(&tree);
        let mut namespace = Namespace::new();
        namespace.parse_block(0, &bytes);
        assert!(namespace.find("\\_CRS").is_none());
    }

    #[test]
    fn finds_device_inside_if() {
        let inner = device(&single("I2C2"), &name(&["_ADR"], &dword(0x0015_0002)));
        let mut payload = vec![ONE_OP];
        payload.extend(inner);
        let mut conditional = vec![IF_OP];
        conditional.extend(pkglen(payload.len()));
        conditional.extend(payload);
        let tree = scope(&absolute(&["_SB_"]), &conditional);
        let namespace = parse_tree(&tree);
        let node = namespace
            .find("\\_SB_.I2C2")
            .expect("conditional controller");
        assert_eq!(node.adr, Some(0x0015_0002));
    }

    #[test]
    fn nearest_with_adr_skips_child_devices() {
        let controller = device(
            &single("I2C1"),
            &[
                name(&["_ADR"], &dword(0x0015_0001)),
                device(&single("TPD0"), &name(&["_HID"], &string("ELAN1200"))),
            ]
            .concat(),
        );
        let mut tree = header();
        tree.extend(controller);
        let mut namespace = Namespace::new();
        namespace.parse_block(0, &tree);
        let node = namespace.find("\\I2C1.TPD0").expect("touchpad");
        let parent = namespace.nearest_with_adr(&node.path).expect("controller");
        assert_eq!(parent.path, "\\I2C1");
        assert_eq!(parent.adr, Some(0x0015_0001));
    }

    #[test]
    fn parent_path_handles_roots() {
        assert_eq!(parent_path("\\_SB_.PCI0.I2C1"), Some("\\_SB_.PCI0"));
        assert_eq!(parent_path("\\_SB_"), None);
        assert_eq!(parent_path("\\"), None);
        assert_eq!(parent_path("\\A.B"), Some("\\A"));
    }

    #[test]
    fn tolerates_truncated_and_noisy_input() {
        let tree = scope(
            &absolute(&["_SB_"]),
            &device(&single("I2C1"), &name(&["_ADR"], &dword(0x0015_0000))),
        );
        for length in 0..tree.len() {
            let mut namespace = Namespace::new();
            namespace.parse_block(0, &tree[..length]);
        }
        let mut noisy = header();
        noisy.extend_from_slice(&tree);
        noisy.push(0x5B);
        noisy.push(0x9F);
        let mut namespace = Namespace::new();
        namespace.parse_block(0, &noisy);
        assert!(namespace.find("\\_SB_.I2C1").is_some());
    }

    #[test]
    fn device_spans_pick_innermost() {
        let inner = device(&single("TPD0"), &name(&["_HID"], &string("PNP0C50")));
        let outer = device(
            &single("I2C1"),
            &[name(&["_ADR"], &dword(0x0015_0001)), inner].concat(),
        );
        let mut tree = header();
        tree.extend(scope(&absolute(&["_SB_"]), &outer));
        let mut namespace = Namespace::new();
        namespace.parse_block(0, &tree);
        let inner_at = position(&tree, b"PNP0C50").expect("inner body");
        let span = namespace.device_at(0, inner_at).expect("inner span");
        assert_eq!(span.path, "\\_SB_.I2C1.TPD0");
        let outer_at = position(&tree, b"_ADR").expect("outer body");
        let span = namespace.device_at(0, outer_at).expect("outer span");
        assert_eq!(span.path, "\\_SB_.I2C1");
        assert!(namespace.device_at(0, 4).is_none());
        assert!(namespace.device_at(1, inner_at).is_none());
    }

    #[test]
    fn normalises_padded_segments() {
        assert_eq!(
            normalise_path("\\_SB_.PCI0.I2C1"),
            normalise_path("\\_SB.PCI0.I2C1")
        );
        assert!(path_eq("\\_SB_.PCI0.I2C1", "\\_SB.PCI0.I2C1"));
        assert!(!path_eq("\\_SB_.PCI0.I2C1", "\\_SB.PCI0.I2C0"));
    }

    #[test]
    fn method_spans_cover_named_methods() {
        let marker = [0xAAu8, 0xBB];
        let body = [0xA4u8, 0x0A, 0x01, marker[0], marker[1]];
        let tree = device(&single("ETPD"), &method(&single("_DSM"), &body));
        let mut bytes = header();
        bytes.extend_from_slice(&tree);
        let mut namespace = Namespace::new();
        namespace.parse_block(0, &bytes);
        let offset = position(&bytes, &marker).expect("method body");
        let span = namespace.method_at(0, offset).expect("method span");
        assert_eq!(span.path, "\\ETPD._DSM");
        assert!(offset >= span.start && offset < span.end);
        assert!(namespace.method_at(0, HEADER_LENGTH).is_none());
        assert!(namespace.method_at(1, offset).is_none());
    }

    #[test]
    fn method_spans_keep_crs_method_flag() {
        let tree = device(
            &single("TPD0"),
            &method(&single("_CRS"), &[0xA4, 0x00]),
        );
        let namespace = parse_tree(&tree);
        let node = namespace.find("\\TPD0").expect("device");
        assert!(node.crs_method);
    }

    #[test]
    fn reads_s5_sleep_types() {
        let node = name(
            &["_S5_"],
            &package(&[dword(5), dword(0), dword(0), dword(0)]),
        );
        let mut bytes = header();
        bytes.extend_from_slice(&node);
        let mut namespace = Namespace::new();
        namespace.parse_block(0, &bytes);
        assert_eq!(namespace.sleep_types(), Some((5, 0)));
    }

    #[test]
    fn reads_memory_ranges_from_fixed_descriptor() {
        let mut descriptor = vec![0x86, 0x09, 0x00, 0x00];
        descriptor.extend_from_slice(&0xEF23_7000u32.to_le_bytes());
        descriptor.extend_from_slice(&0x0000_1000u32.to_le_bytes());
        let ranges = memory_ranges(&descriptor);
        assert_eq!(ranges, vec![(0xEF23_7000, 0x1000)]);
    }
}
