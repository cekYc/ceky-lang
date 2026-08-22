//! Native C compiler discovery and invocation for Stage-0.

use std::env;
use std::error::Error;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_STAGE: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CompilerKind {
    GnuLike,
    Msvc,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Compiler {
    program: PathBuf,
    kind: CompilerKind,
}

impl Compiler {
    #[must_use]
    pub fn new(program: impl Into<PathBuf>, kind: CompilerKind) -> Self {
        Self {
            program: program.into(),
            kind,
        }
    }

    #[must_use]
    pub fn program(&self) -> &Path {
        &self.program
    }

    #[must_use]
    pub const fn kind(&self) -> CompilerKind {
        self.kind
    }
}

#[derive(Debug)]
pub enum ToolchainError {
    NotFound,
    InvalidOutput(PathBuf),
    Io {
        operation: &'static str,
        path: PathBuf,
        source: io::Error,
    },
    CompilerFailed {
        program: PathBuf,
        status: ExitStatus,
        stdout: String,
        stderr: String,
    },
}

impl fmt::Display for ToolchainError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound => formatter
                .write_str("no C compiler found; set LANGC_CC or install GCC, Clang, or MSVC"),
            Self::InvalidOutput(path) => {
                write!(formatter, "invalid native output path `{}`", path.display())
            }
            Self::Io {
                operation,
                path,
                source,
            } => write!(
                formatter,
                "failed to {operation} `{}`: {source}",
                path.display()
            ),
            Self::CompilerFailed {
                program,
                status,
                stdout,
                stderr,
            } => {
                write!(
                    formatter,
                    "C compiler `{}` failed with {status}",
                    program.display()
                )?;
                let stdout = stdout.trim();
                let stderr = stderr.trim();
                match (stdout.is_empty(), stderr.is_empty(), stdout == stderr) {
                    (true, true, _) => {}
                    (false, true, _) | (false, false, true) => {
                        write!(formatter, ":\n{stdout}")?;
                    }
                    (true, false, _) => write!(formatter, ":\n{stderr}")?,
                    (false, false, false) => write!(
                        formatter,
                        "\ncompiler stdout:\n{stdout}\ncompiler stderr:\n{stderr}"
                    )?,
                }
                Ok(())
            }
        }
    }
}

impl Error for ToolchainError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}

/// Discovers a usable native C compiler in deterministic preference order.
pub fn discover() -> Result<Compiler, ToolchainError> {
    for candidate in compiler_candidates() {
        if probe(&candidate) {
            return Ok(candidate);
        }
    }
    Err(ToolchainError::NotFound)
}

/// Compiles a complete C translation unit to a native executable.
pub fn compile_c(source: &str, output: &Path) -> Result<Compiler, ToolchainError> {
    let compiler = discover()?;
    compile_c_with(&compiler, source, output)?;
    Ok(compiler)
}

/// Compiles with an explicitly selected compiler.
pub fn compile_c_with(
    compiler: &Compiler,
    source: &str,
    output: &Path,
) -> Result<(), ToolchainError> {
    let parent = output
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    if output.file_name().is_none()
        || !parent.is_dir()
        || fs::symlink_metadata(output).is_ok_and(|metadata| !metadata.file_type().is_file())
    {
        return Err(ToolchainError::InvalidOutput(output.to_path_buf()));
    }

    let staging = StagingDirectory::create(parent)?;
    let source_path = staging.path.join("program.c");
    let object_path = staging.path.join("program.obj");
    let compiler_output = staging.path.join(if env::consts::EXE_EXTENSION.is_empty() {
        "program".to_owned()
    } else {
        format!("program.{}", env::consts::EXE_EXTENSION)
    });
    fs::write(&source_path, source).map_err(|source| ToolchainError::Io {
        operation: "write generated C source",
        path: source_path.clone(),
        source,
    })?;

    let mut command = compiler_command(compiler);
    match compiler.kind {
        CompilerKind::GnuLike => {
            command
                .arg("-std=c11")
                .arg("-Wall")
                .arg("-Wextra")
                .arg("-Wpedantic")
                .arg(&source_path)
                .arg("-o")
                .arg(&compiler_output);
        }
        CompilerKind::Msvc => {
            command
                .arg("/nologo")
                .arg("/TC")
                .arg("/std:c11")
                .arg("/utf-8")
                .arg("/W4")
                .arg(&source_path)
                .arg(format!("/Fo:{}", object_path.display()))
                .arg(format!("/Fe:{}", compiler_output.display()));
        }
    }
    let result = command.output().map_err(|source| ToolchainError::Io {
        operation: "start C compiler",
        path: compiler.program.clone(),
        source,
    })?;
    if !result.status.success() {
        return Err(ToolchainError::CompilerFailed {
            program: compiler.program.clone(),
            status: result.status,
            stdout: String::from_utf8_lossy(&result.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&result.stderr).into_owned(),
        });
    }
    if !compiler_output.is_file() {
        return Err(ToolchainError::Io {
            operation: "locate compiler output",
            path: compiler_output,
            source: io::Error::new(io::ErrorKind::NotFound, "compiler produced no executable"),
        });
    }
    publish_output(&compiler_output, output, &staging.path)
}

fn publish_output(staged: &Path, output: &Path, staging: &Path) -> Result<(), ToolchainError> {
    let backup = staging.join("previous-output");
    let had_output = output.exists();
    if had_output {
        fs::rename(output, &backup).map_err(|source| ToolchainError::Io {
            operation: "preserve previous native output",
            path: output.to_path_buf(),
            source,
        })?;
    }

    if let Err(source) = fs::rename(staged, output) {
        if had_output {
            let _ = fs::rename(&backup, output);
        }
        return Err(ToolchainError::Io {
            operation: "publish native output",
            path: output.to_path_buf(),
            source,
        });
    }
    Ok(())
}

fn compiler_candidates() -> Vec<Compiler> {
    let mut programs = Vec::<PathBuf>::new();
    for variable in ["LANGC_CC", "CC"] {
        if let Some(value) = env::var_os(variable).filter(|value| !value.is_empty()) {
            push_unique(&mut programs, PathBuf::from(value));
        }
    }
    for name in ["clang", "gcc", "cc", "cl"] {
        push_unique(&mut programs, PathBuf::from(name));
    }
    if cfg!(windows) {
        for path in [
            r"C:\msys64\mingw64\bin\gcc.exe",
            r"C:\msys64\ucrt64\bin\gcc.exe",
            r"C:\msys64\clang64\bin\clang.exe",
        ] {
            push_unique(&mut programs, PathBuf::from(path));
        }
    }
    programs
        .into_iter()
        .map(|program| {
            let kind = compiler_kind(&program);
            Compiler::new(program, kind)
        })
        .collect()
}

fn push_unique(programs: &mut Vec<PathBuf>, program: PathBuf) {
    if !programs.contains(&program) {
        programs.push(program);
    }
}

fn compiler_kind(program: &Path) -> CompilerKind {
    let stem = program
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or_default();
    if stem.eq_ignore_ascii_case("cl") {
        CompilerKind::Msvc
    } else {
        CompilerKind::GnuLike
    }
}

fn probe(compiler: &Compiler) -> bool {
    let argument = match compiler.kind {
        CompilerKind::GnuLike => "--version",
        CompilerKind::Msvc => "/?",
    };
    compiler_command(compiler)
        .arg(argument)
        .output()
        .is_ok_and(|output| output.status.success() || compiler.kind == CompilerKind::Msvc)
}

fn compiler_command(compiler: &Compiler) -> Command {
    let mut command = Command::new(&compiler.program);
    if let Some(directory) = compiler.program.parent().filter(|path| path.is_dir()) {
        // Standalone MSYS2/MinGW executables need their sibling runtime DLLs
        // and binutils discoverable even when that installation is not on the
        // parent process PATH.
        let mut paths = vec![directory.to_path_buf()];
        if let Some(existing) = env::var_os("PATH") {
            paths.extend(env::split_paths(&existing));
        }
        if let Ok(joined) = env::join_paths(paths) {
            command.env("PATH", joined);
        }
    }
    command
}

struct StagingDirectory {
    path: PathBuf,
}

impl StagingDirectory {
    fn create(parent: &Path) -> Result<Self, ToolchainError> {
        loop {
            let serial = NEXT_STAGE.fetch_add(1, Ordering::Relaxed);
            let path = parent.join(format!(".langc-stage0-{}-{serial}", std::process::id()));
            match fs::create_dir(&path) {
                Ok(()) => return Ok(Self { path }),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(source) => {
                    return Err(ToolchainError::Io {
                        operation: "create C compiler staging directory",
                        path,
                        source,
                    });
                }
            }
        }
    }
}

impl Drop for StagingDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

#[cfg(test)]
mod tests {
    use super::{CompilerKind, ToolchainError, compile_c_with, compiler_kind, discover};
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::process::Command;

    #[test]
    fn classifies_compiler_names_without_shell_parsing() {
        assert_eq!(compiler_kind(Path::new("cl.exe")), CompilerKind::Msvc);
        assert_eq!(compiler_kind(Path::new("gcc")), CompilerKind::GnuLike);
        assert_eq!(compiler_kind(Path::new("clang.exe")), CompilerKind::GnuLike);
    }

    #[test]
    fn an_explicit_missing_compiler_is_a_typed_io_error() {
        let compiler = super::Compiler::new(
            "definitely-not-a-real-langc-compiler",
            CompilerKind::GnuLike,
        );
        let root = fixture("missing");
        let output = root.join(executable_name("program"));
        let error = compile_c_with(&compiler, "int main(void){return 0;}", &output)
            .expect_err("missing compiler must fail");
        assert!(matches!(error, ToolchainError::Io { .. }));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn compiler_failure_renders_stdout_only_diagnostics() {
        let status = if cfg!(windows) {
            Command::new("cmd").args(["/d", "/c", "exit 2"]).status()
        } else {
            Command::new("sh").args(["-c", "exit 2"]).status()
        }
        .expect("obtain a failing status");
        let error = ToolchainError::CompilerFailed {
            program: "cl.exe".into(),
            status,
            stdout: "program.c(1): error C2143: syntax error\n".into(),
            stderr: String::new(),
        };
        let rendered = error.to_string();
        assert!(rendered.contains("error C2143"));
        assert!(rendered.contains("cl.exe"));
    }

    #[test]
    fn discovered_compiler_builds_and_runs_a_path_with_spaces() {
        let Ok(compiler) = discover() else {
            return;
        };
        let root = fixture("path with spaces");
        let output = root.join(executable_name("native program"));
        compile_c_with(&compiler, "int main(void){return 0;}", &output)
            .expect("compile smoke program");
        assert!(Command::new(&output).status().expect("run smoke").success());
        let _ = fs::remove_file(&output);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn failed_rebuild_preserves_the_previous_executable() {
        let Ok(compiler) = discover() else {
            return;
        };
        let root = fixture("preserve failed output");
        let output = root.join(executable_name("program"));
        fs::write(&output, b"previous executable bytes").unwrap();

        compile_c_with(&compiler, "this is not C", &output)
            .expect_err("invalid generated C must fail");
        assert_eq!(fs::read(&output).unwrap(), b"previous executable bytes");
        let _ = fs::remove_file(&output);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn an_existing_directory_is_never_replaced_as_output() {
        let Ok(compiler) = discover() else {
            return;
        };
        let root = fixture("preserve directory output");
        let output = root.join("existing-directory");
        fs::create_dir(&output).unwrap();
        let marker = output.join("keep.txt");
        fs::write(&marker, b"keep me").unwrap();

        assert!(matches!(
            compile_c_with(&compiler, "int main(void){return 0;}", &output),
            Err(ToolchainError::InvalidOutput(_))
        ));
        assert_eq!(fs::read(&marker).unwrap(), b"keep me");
        let _ = fs::remove_dir_all(root);
    }

    fn fixture(suffix: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "langc-toolchain-test-{}-{suffix}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir(&root).unwrap();
        root
    }

    fn executable_name(stem: &str) -> OsString {
        if cfg!(windows) {
            format!("{stem}.exe").into()
        } else {
            stem.into()
        }
    }

    use std::ffi::OsString;
}
