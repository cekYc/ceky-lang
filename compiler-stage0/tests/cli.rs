use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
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
                .join(format!("langc-stage0-cli-{}-{serial}", std::process::id()));
            match fs::create_dir(&root) {
                Ok(()) => return Self { root },
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => panic!("create CLI fixture directory: {error}"),
            }
        }
    }

    fn source(&self, name: &str, contents: impl AsRef<[u8]>) -> PathBuf {
        let path = self.root.join(name);
        fs::write(&path, contents).expect("write CLI fixture source");
        path
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn invoke<I, S>(arguments: I) -> Output
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    Command::new(env!("CARGO_BIN_EXE_langc"))
        .args(arguments)
        .output()
        .expect("run langc")
}

fn stdout(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).expect("langc stdout is UTF-8")
}

fn stderr(output: &Output) -> String {
    String::from_utf8(output.stderr.clone()).expect("langc stderr is UTF-8")
}

#[test]
fn all_three_commands_accept_a_clean_source() {
    let fixture = Fixture::new();
    let source = fixture.source("clean.lang", "fn main() -> i32 { 0 }");

    let checked = invoke([OsStr::new("check"), source.as_os_str()]);
    assert!(checked.status.success(), "{}", stderr(&checked));
    assert_eq!(stdout(&checked), "check succeeded\n");
    assert!(stderr(&checked).is_empty());

    let tokens = invoke([OsStr::new("tokens"), source.as_os_str()]);
    assert!(tokens.status.success(), "{}", stderr(&tokens));
    assert!(stdout(&tokens).contains("FN"));
    assert!(stdout(&tokens).contains("EOF"));
    assert!(stdout(&tokens).contains("\"main\""));
    assert!(stderr(&tokens).is_empty());

    let ast = invoke([OsStr::new("ast"), source.as_os_str()]);
    assert!(ast.status.success(), "{}", stderr(&ast));
    assert!(stdout(&ast).contains("SourceFile @0:"));
    assert!(stdout(&ast).contains("Function \"main\""));
    assert!(stdout(&ast).contains("Integer \"0\""));
    assert!(stderr(&ast).is_empty());
}

#[test]
fn ast_reports_a_located_error_and_retains_a_later_function() {
    let fixture = Fixture::new();
    let source = fixture.source("recover.lang", "fn broken( { 1; } fn good() -> i32 { 42 }");

    let output = invoke([OsStr::new("ast"), source.as_os_str()]);
    assert!(!output.status.success());
    assert!(stdout(&output).contains("Function \"good\""));
    assert!(!stdout(&output).contains("Function \"broken\""));
    assert!(stderr(&output).contains("error[P"));
    assert!(stderr(&output).contains("recover.lang:1:"));
}

#[test]
fn token_inspection_survives_lexical_errors() {
    let fixture = Fixture::new();
    let source = fixture.source("lex-error.lang", "fn main() { @ }");

    let output = invoke([OsStr::new("tokens"), source.as_os_str()]);
    assert!(!output.status.success());
    assert!(stdout(&output).contains("ERROR"));
    assert!(stdout(&output).contains("EOF"));
    assert!(stderr(&output).contains("error[L0001]"));
    assert!(stderr(&output).contains("lex-error.lang:1:"));
}

#[test]
fn failed_check_never_prints_success() {
    let fixture = Fixture::new();
    let source = fixture.source("parse-error.lang", "fn main( {");

    let output = invoke([OsStr::new("check"), source.as_os_str()]);
    assert!(!output.status.success());
    assert!(stdout(&output).is_empty());
    assert!(stderr(&output).contains("error[P"));
    assert!(stderr(&output).contains("parse-error.lang:1:"));
}

#[test]
fn missing_source_file_is_a_driver_error() {
    let fixture = Fixture::new();
    let missing = fixture.root.join("missing.lang");

    let output = invoke([OsStr::new("check"), missing.as_os_str()]);
    assert!(!output.status.success());
    assert!(stdout(&output).is_empty());
    assert!(stderr(&output).contains("error: failed to read"));
    assert!(stderr(&output).contains("missing.lang"));
}

#[test]
fn invalid_utf8_is_rejected_before_compilation() {
    let fixture = Fixture::new();
    let source = fixture.source("invalid-utf8.lang", [b'f', b'n', b' ', 0xff]);

    let output = invoke([OsStr::new("ast"), source.as_os_str()]);
    assert!(!output.status.success());
    assert!(stdout(&output).is_empty());
    assert!(stderr(&output).contains("error:"));
    assert!(stderr(&output).contains("invalid-utf8.lang is not valid UTF-8"));
    assert!(stderr(&output).contains("byte 3"));
}

#[test]
fn invalid_command_shapes_print_usage_and_fail() {
    let fixture = Fixture::new();
    let source = fixture.source("clean.lang", "fn main() -> i32 { 0 }");

    for arguments in [
        Vec::<&OsStr>::new(),
        vec![OsStr::new("unknown"), source.as_os_str()],
        vec![OsStr::new("check")],
        vec![OsStr::new("check"), source.as_os_str(), OsStr::new("extra")],
    ] {
        let output = invoke(arguments);
        assert!(!output.status.success());
        assert!(stdout(&output).is_empty());
        assert!(stderr(&output).contains("error:"));
        assert!(stderr(&output).contains("usage: langc <check|tokens|ast|hir|mir|emit-c> FILE"));
    }
}

#[test]
fn dumps_are_byte_for_byte_deterministic() {
    let fixture = Fixture::new();
    let source = fixture.source("stable.lang", "fn answer() -> i32 { 42 }");

    for command in ["tokens", "ast"] {
        let first = invoke([OsStr::new(command), source.as_os_str()]);
        let second = invoke([OsStr::new(command), source.as_os_str()]);
        assert!(first.status.success(), "{}", stderr(&first));
        assert_eq!(first.stdout, second.stdout);
        assert_eq!(first.stderr, second.stderr);
    }
}

#[test]
fn source_paths_may_contain_spaces() {
    let fixture = Fixture::new();
    let source = fixture.source("file with spaces.lang", "fn main() -> i32 { 0 }");

    let output = invoke([OsStr::new("check"), path_os_str(&source)]);
    assert!(output.status.success(), "{}", stderr(&output));
}

#[test]
fn semantic_errors_are_rendered_and_stop_the_pipeline() {
    let fixture = Fixture::new();
    let source = fixture.source(
        "immutable.lang",
        "fn main() -> i32 { let value: i32 = 1; value = 2; 0 }",
    );

    for command in ["check", "hir", "mir", "emit-c", "build"] {
        let output = invoke([OsStr::new(command), source.as_os_str()]);
        assert_eq!(
            output.status.code(),
            Some(1),
            "{command}: {}",
            stderr(&output)
        );
        assert!(stdout(&output).is_empty(), "{command}");
        assert!(stderr(&output).contains("error[T0005]"), "{command}");
        assert!(stderr(&output).contains("immutable.lang:1:"), "{command}");
    }
}

#[test]
fn semantic_and_backend_dumps_are_deterministic() {
    let fixture = Fixture::new();
    let source = fixture.source(
        "stable.lang",
        "fn twice(value: i32) -> i32 { value * 2 } fn main() -> i32 { twice(4) }",
    );

    for command in ["hir", "mir", "emit-c"] {
        let first = invoke([OsStr::new(command), source.as_os_str()]);
        let second = invoke([OsStr::new(command), source.as_os_str()]);
        assert!(first.status.success(), "{command}: {}", stderr(&first));
        assert!(first.stderr.is_empty(), "{command}: {}", stderr(&first));
        assert_eq!(first.stdout, second.stdout, "{command}");
        assert_eq!(first.stderr, second.stderr, "{command}");
        assert!(!first.stdout.is_empty(), "{command}");
    }
}

#[test]
fn statically_true_computed_while_condition_reaches_valid_mir() {
    let fixture = Fixture::new();
    let source = fixture.source("infinite.lang", "fn main() -> i32 { while !false {} }");

    for command in ["check", "mir", "emit-c"] {
        let output = invoke([OsStr::new(command), source.as_os_str()]);
        assert!(output.status.success(), "{command}: {}", stderr(&output));
        assert!(stderr(&output).is_empty(), "{command}: {}", stderr(&output));
    }
}

#[test]
fn computed_short_circuit_condition_agrees_across_hir_and_mir() {
    let fixture = Fixture::new();
    for (name, text) in [
        (
            "computed-and.lang",
            "fn main() -> i32 { !false && { return 0; true }; }",
        ),
        (
            "computed-or.lang",
            "fn main() -> i32 { !true || { return 0; false }; }",
        ),
    ] {
        let source = fixture.source(name, text);
        for command in ["check", "mir", "emit-c"] {
            let output = invoke([OsStr::new(command), source.as_os_str()]);
            assert!(output.status.success(), "{command}: {}", stderr(&output));
        }
    }
}

#[test]
fn computed_if_condition_agrees_across_hir_and_mir() {
    let fixture = Fixture::new();
    let source = fixture.source(
        "computed-if.lang",
        "fn main() -> i32 { if !false { return 0; } else { 1 }; }",
    );
    for command in ["check", "mir", "emit-c"] {
        let output = invoke([OsStr::new(command), source.as_os_str()]);
        assert!(output.status.success(), "{command}: {}", stderr(&output));
    }
}

#[test]
fn build_accepts_explicit_paths_with_spaces_and_runs_the_result() {
    let fixture = Fixture::new();
    let source = fixture.source(
        "fibonacci program.lang",
        "fn fibonacci(n: i32) -> i32 { let mut a: i32 = 0; let mut b: i32 = 1; let mut i: i32 = 0; while i < n { let next: i32 = a + b; a = b; b = next; i += 1; } a } fn main() -> i32 { if fibonacci(10) == 55 { 0 } else { 1 } }",
    );
    let native = fixture.root.join(executable_name("native program"));

    let built = invoke([
        OsStr::new("build"),
        source.as_os_str(),
        OsStr::new("-o"),
        native.as_os_str(),
    ]);
    assert!(built.status.success(), "{}", stderr(&built));
    assert!(stderr(&built).is_empty());
    assert_eq!(stdout(&built), format!("built {}\n", native.display()));
    assert!(native.is_file());

    let result = Command::new(&native).output().expect("run native program");
    assert!(
        result.status.success(),
        "native program returned {}",
        result.status
    );
    assert!(result.stdout.is_empty());
    assert!(result.stderr.is_empty());
}

#[test]
fn build_uses_a_noncolliding_default_output_and_runs_it() {
    let fixture = Fixture::new();
    let source = fixture.source("default.lang", "fn main() -> i32 { 0 }");
    let native = if std::env::consts::EXE_EXTENSION.is_empty() {
        source.with_extension("")
    } else {
        source.with_extension(std::env::consts::EXE_EXTENSION)
    };

    let built = invoke([OsStr::new("build"), source.as_os_str()]);
    assert!(built.status.success(), "{}", stderr(&built));
    assert_eq!(stdout(&built), format!("built {}\n", native.display()));
    assert!(native.is_file());
    assert!(
        Command::new(&native)
            .status()
            .expect("run native program")
            .success()
    );
}

#[test]
fn build_rejects_overwriting_its_source_through_a_relative_alias() {
    let fixture = Fixture::new();
    let source = fixture.source("program.lang", "fn main() -> i32 { 0 }");
    let alias = fixture.root.join("child").join("..").join("program.lang");
    fs::create_dir(fixture.root.join("child")).expect("create alias directory");

    let output = invoke([
        OsStr::new("build"),
        source.as_os_str(),
        OsStr::new("-o"),
        alias.as_os_str(),
    ]);
    assert_eq!(output.status.code(), Some(2));
    assert!(stdout(&output).is_empty());
    assert!(stderr(&output).contains("source and native output paths must differ"));
}

#[test]
fn pathological_expression_exits_with_a_diagnostic_instead_of_crashing() {
    let fixture = Fixture::new();
    let source = fixture.source(
        "pathological.lang",
        format!("fn f() {{ {}value }}", "value + ".repeat(20_000)),
    );

    for command in ["check", "ast"] {
        let output = invoke([OsStr::new(command), source.as_os_str()]);
        assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
        assert!(stderr(&output).contains("error[P0006]"));
        assert!(!stderr(&output).contains("stack overflow"));
    }
}

fn path_os_str(path: &Path) -> &OsStr {
    path.as_os_str()
}

fn executable_name(stem: &str) -> std::ffi::OsString {
    if std::env::consts::EXE_EXTENSION.is_empty() {
        stem.into()
    } else {
        format!("{stem}.{}", std::env::consts::EXE_EXTENSION).into()
    }
}
