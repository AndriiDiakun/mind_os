use alloc::string::String;
use alloc::vec::Vec;
use crate::kernel::drivers::block::BlockDevice;
use crate::kernel::fs::entry::NodeId;
use crate::kernel::fs::volume::FileSystem;
use crate::kernel::fs::FsError;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PathSpec {
    pub drive: Option<u8>,
    pub absolute: bool,
    pub segments: Vec<String>,
    pub trailing_sep: bool,
}

pub struct Resolved {
    pub dir: NodeId,
    pub stack: Vec<(String, NodeId)>,
}

pub fn parse(input: &str) -> PathSpec {
    let text = input.trim();
    let bytes = text.as_bytes();
    let mut drive = None;
    let mut rest = text;
    if bytes.len() >= 2 && bytes[1] == b':' && bytes[0].is_ascii_alphabetic() {
        drive = Some(bytes[0].to_ascii_uppercase() - b'A');
        rest = &text[2..];
    }
    let absolute = drive.is_some() || rest.starts_with('/') || rest.starts_with('\\');
    let mut segments = Vec::new();
    for part in rest.split(|c| c == '/' || c == '\\') {
        if part.is_empty() || part == "." {
            continue;
        }
        segments.push(String::from(part));
    }
    let trailing_sep = rest.ends_with('/') || rest.ends_with('\\');
    PathSpec {
        drive,
        absolute,
        segments,
        trailing_sep,
    }
}

pub fn join(drive: u8, stack: &[(String, NodeId)]) -> String {
    let mut path = String::new();
    path.push((b'A' + (drive % 26)) as char);
    path.push_str(":\\");
    for (name, _) in stack {
        path.push_str(name);
        path.push('\\');
    }
    path
}

pub fn split_parent(spec: &PathSpec) -> Option<(PathSpec, String)> {
    let (name, rest) = spec.segments.split_last()?;
    if name == ".." {
        return None;
    }
    Some((
        PathSpec {
            drive: spec.drive,
            absolute: spec.absolute,
            segments: rest.to_vec(),
            trailing_sep: false,
        },
        name.clone(),
    ))
}

pub fn resolve(
    fs: &dyn FileSystem,
    drive: &dyn BlockDevice,
    cwd: NodeId,
    cwd_stack: &[(String, NodeId)],
    spec: &PathSpec,
) -> Result<Resolved, FsError> {
    let mut stack = if spec.absolute {
        Vec::new()
    } else {
        cwd_stack.to_vec()
    };
    let mut dir = if spec.absolute { fs.root() } else { cwd };
    for segment in &spec.segments {
        if segment == ".." {
            match stack.pop() {
                Some((_, parent)) => dir = parent,
                None => dir = fs.root(),
            }
            continue;
        }
        let entry = fs.lookup(drive, dir, segment)?;
        if !entry.is_dir {
            return Err(FsError::DirNotFound);
        }
        stack.push((entry.name, dir));
        dir = entry.node;
    }
    Ok(Resolved { dir, stack })
}

pub fn ensure_dir(
    fs: &dyn FileSystem,
    drive: &dyn BlockDevice,
    cwd: NodeId,
    cwd_stack: &[(String, NodeId)],
    spec: &PathSpec,
) -> Result<Resolved, FsError> {
    let mut stack = if spec.absolute {
        Vec::new()
    } else {
        cwd_stack.to_vec()
    };
    let mut dir = if spec.absolute { fs.root() } else { cwd };
    for segment in &spec.segments {
        if segment == ".." {
            match stack.pop() {
                Some((_, parent)) => dir = parent,
                None => dir = fs.root(),
            }
            continue;
        }
        match fs.lookup(drive, dir, segment) {
            Ok(entry) if entry.is_dir => {
                stack.push((entry.name, dir));
                dir = entry.node;
            }
            Ok(_) => return Err(FsError::Exists),
            Err(FsError::NotFound) => {
                let node = fs.create_dir(drive, dir, segment)?;
                stack.push((segment.clone(), dir));
                dir = node;
            }
            Err(err) => return Err(err),
        }
    }
    Ok(Resolved { dir, stack })
}
