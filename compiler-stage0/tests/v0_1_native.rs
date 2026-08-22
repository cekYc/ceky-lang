use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_FIXTURE: AtomicU64 = AtomicU64::new(0);

struct Fixture {
    root: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        loop {
            let serial = NEXT_FIXTURE.fetch_add(1, Ordering::Relaxed);
            let root = std::env::temp_dir()
                .join(format!("langc-v0-1-native-{}-{serial}", std::process::id()));
            match fs::create_dir(&root) {
                Ok(()) => return Self { root },
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => panic!("create native fixture: {error}"),
            }
        }
    }

    fn executable(&self, stem: &str) -> PathBuf {
        self.root.join(if cfg!(windows) {
            format!("{stem}.exe")
        } else {
            stem.to_owned()
        })
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("compiler crate has a workspace parent")
        .to_path_buf()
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

fn build(path: &Path, output: &Path) {
    let result = Command::new(env!("CARGO_BIN_EXE_langc"))
        .args([
            OsStr::new("build"),
            path.as_os_str(),
            OsStr::new("-o"),
            output.as_os_str(),
        ])
        .output()
        .unwrap_or_else(|error| panic!("start langc for {}: {error}", path.display()));
    assert!(
        result.status.success(),
        "langc build {} failed:\n{}",
        path.display(),
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(
        output.is_file(),
        "langc did not create {}",
        output.display()
    );
}

#[test]
fn required_algorithms_and_scalar_contracts_run_natively() {
    let fixture = Fixture::new();
    let mut files = language_files("examples/v0_1");
    for required in [
        "fibonacci.lang",
        "factorial.lang",
        "iterative_sum.lang",
        "prime_checker.lang",
    ] {
        assert!(
            files
                .iter()
                .any(|path| path.file_name() == Some(OsStr::new(required))),
            "required Gate B example `{required}` is missing"
        );
    }
    files.extend(language_files("tests/pass/v0_1"));
    assert!(!files.is_empty());

    for (index, path) in files.iter().enumerate() {
        let output = fixture.executable(&format!("success-{index}"));
        build(path, &output);
        let status = Command::new(&output)
            .status()
            .unwrap_or_else(|error| panic!("run {}: {error}", path.display()));
        assert!(status.success(), "{} returned {status}", path.display());
    }
}

#[test]
fn dynamic_integer_failures_trap_in_native_code() {
    let fixture = Fixture::new();
    let files = language_files("tests/run-fail/v0_1");
    assert!(!files.is_empty());

    for (index, path) in files.iter().enumerate() {
        let output = fixture.executable(&format!("trap-{index}"));
        build(path, &output);
        let result = Command::new(&output)
            .output()
            .unwrap_or_else(|error| panic!("run {}: {error}", path.display()));
        assert!(!result.status.success(), "{} did not trap", path.display());
        assert!(
            String::from_utf8_lossy(&result.stderr).contains("lang runtime trap:"),
            "{} produced unexpected stderr: {}",
            path.display(),
            String::from_utf8_lossy(&result.stderr)
        );
    }
}
