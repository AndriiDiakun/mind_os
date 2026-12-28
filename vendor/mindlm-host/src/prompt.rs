use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

#[derive(Debug)]
pub enum Source {
    Text(String),
    File(PathBuf),
    Stdin,
}

pub fn validate(text: &str, file: Option<&Path>, stdin: bool) -> Result<(), String> {
    if file.is_some() && stdin {
        return Err(String::from("--prompt-file cannot be used with --stdin"));
    }
    if file.is_some() && !text.trim().is_empty() {
        return Err(String::from(
            "--prompt-file cannot be used with prompt text",
        ));
    }
    Ok(())
}

pub fn resolve(text: &str, file: Option<&Path>, stdin: bool) -> Result<Source, String> {
    validate(text, file, stdin)?;
    Ok(match file {
        Some(path) => Source::File(path.to_path_buf()),
        None if stdin => Source::Stdin,
        None => Source::Text(text.to_string()),
    })
}

pub fn require_text(text: &str) -> Result<(), String> {
    if text.trim().is_empty() {
        return Err(String::from(
            "give a prompt on the command line, pass --stdin or --prompt-file",
        ));
    }
    Ok(())
}

pub fn read(source: &Source) -> Result<String, String> {
    match source {
        Source::Text(text) => Ok(text.clone()),
        Source::File(path) => read_file(path),
        Source::Stdin => read_stdin(),
    }
}

fn read_file(path: &Path) -> Result<String, String> {
    let text = fs::read_to_string(path)
        .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    Ok(strip_bom(text))
}

fn read_stdin() -> Result<String, String> {
    let mut text = String::new();
    std::io::stdin()
        .read_to_string(&mut text)
        .map_err(|error| format!("cannot read stdin: {error}"))?;
    Ok(strip_bom(text))
}

fn strip_bom(text: String) -> String {
    match text.strip_prefix('\u{feff}') {
        Some(rest) => rest.to_string(),
        None => text,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str, contents: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("mindlm-{name}-{}.txt", std::process::id()));
        fs::write(&path, contents).expect("write");
        path
    }

    #[test]
    fn keeps_a_text_prompt() {
        let source = resolve("hello", None, false).expect("source");
        assert_eq!(read(&source).expect("read"), "hello");
    }

    #[test]
    fn prefers_stdin_over_text() {
        let source = resolve("hello", None, true).expect("source");
        assert!(matches!(source, Source::Stdin));
    }

    #[test]
    fn reads_a_file_without_the_byte_order_mark() {
        let path = scratch("prompt-bom", "\u{feff}hello");
        let source = resolve("", Some(&path), false).expect("source");
        assert_eq!(read(&source).expect("read"), "hello");
        fs::remove_file(path).expect("remove");
    }

    #[test]
    fn rejects_a_file_together_with_stdin() {
        let path = scratch("prompt-stdin", "hello");
        let error = resolve("", Some(&path), true).expect_err("conflict");
        assert_eq!(error, "--prompt-file cannot be used with --stdin");
        fs::remove_file(path).expect("remove");
    }

    #[test]
    fn rejects_a_file_together_with_text() {
        let path = scratch("prompt-text", "hello");
        let error = resolve("hi", Some(&path), false).expect_err("conflict");
        assert_eq!(error, "--prompt-file cannot be used with prompt text");
        fs::remove_file(path).expect("remove");
    }

    #[test]
    fn rejects_empty_and_whitespace_prompts() {
        let error = require_text("").expect_err("empty");
        assert_eq!(
            error,
            "give a prompt on the command line, pass --stdin or --prompt-file"
        );
        assert!(require_text(" \n\t ").is_err());
        require_text("hello").expect("valid");
    }
}
