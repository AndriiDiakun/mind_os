use std::path::Path;
use std::process::ExitCode;

use mindlm_core::gguf::Gguf;

use crate::file_source::FileSource;

pub fn open(path: &Path) -> Result<Gguf<FileSource>, ExitCode> {
    let source = match FileSource::open(path) {
        Ok(source) => source,
        Err(error) => {
            eprintln!("cannot open {}: {error}", path.display());
            return Err(ExitCode::from(1));
        }
    };
    match Gguf::open(source) {
        Ok(gguf) => Ok(gguf),
        Err(error) => {
            eprintln!("{}: {error}", path.display());
            Err(ExitCode::from(1))
        }
    }
}
