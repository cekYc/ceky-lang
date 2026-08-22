use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("compiler crate has a workspace parent")
        .to_path_buf()
}

fn invoke(command: &str, path: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_langc"))
        .args([OsStr::new(command), path.as_os_str()])
        .output()
        .expect("run langc on repository corpus")
}

fn language_files(directory: &str) -> Vec<PathBuf> {
    let mut files = fs::read_dir(workspace().join(directory))
        .expect("corpus directory exists")
        .map(|entry| entry.expect("read corpus entry").path())
        .filter(|path| path.extension() == Some(OsStr::new("lang")))
        .collect::<Vec<_>>();
    files.sort();
    files
}

#[test]
fn v0_0_pass_corpus_remains_syntactically_valid() {
    let files = language_files("tests/pass/v0_0");
    assert!(!files.is_empty());
    for path in files {
        let output = invoke("ast", &path);
        assert!(
            output.status.success(),
            "{} failed:\n{}",
            path.display(),
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[test]
fn fail_corpus_is_rejected_with_located_diagnostics() {
    let files = language_files("tests/fail/v0_0");
    assert!(!files.is_empty());
    for path in files {
        let output = invoke("check", &path);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(
            output.status.code(),
            Some(1),
            "{}: {stderr}",
            path.display()
        );
        assert!(stderr.contains("error[P"), "{}: {stderr}", path.display());
        assert!(stderr.contains(":1:"), "{}: {stderr}", path.display());
    }
}

#[test]
fn v0_0_examples_are_syntactically_valid() {
    let files = language_files("examples/v0_0");
    assert!(!files.is_empty());
    for path in files {
        let output = invoke("ast", &path);
        assert!(
            output.status.success(),
            "{} failed:\n{}",
            path.display(),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(String::from_utf8_lossy(&output.stdout).contains("Function"));
    }
}
