//! Command-line orchestration for the Stage-0 compiler.
//!
//! This module owns process-independent argument handling and output routing.
//! Compiler passes return data; only the driver writes user-facing output.

use std::ffi::{OsStr, OsString};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use crate::diagnostics::{Diagnostic, PlainRenderer, Severity};
use crate::source::SourceMap;
use crate::{ast, c_backend, check, hir, lexer, mir, parser, resolve, toolchain};

/// The stable process status produced by the command-line driver.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum ExitStatus {
    Success = 0,
    CompilationError = 1,
    UsageError = 2,
    SourceError = 3,
    ToolchainError = 4,
    InternalError = 70,
    OutputError = 74,
}

impl ExitStatus {
    #[must_use]
    pub const fn code(self) -> u8 {
        self as u8
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Command {
    Check,
    Tokens,
    Ast,
    Hir,
    Mir,
    EmitC,
    Build,
}

impl Command {
    fn parse(argument: &OsStr) -> Option<Self> {
        match argument.to_str()? {
            "check" => Some(Self::Check),
            "tokens" => Some(Self::Tokens),
            "ast" => Some(Self::Ast),
            "hir" => Some(Self::Hir),
            "mir" => Some(Self::Mir),
            "emit-c" => Some(Self::EmitC),
            "build" => Some(Self::Build),
            _ => None,
        }
    }
}

/// Runs `langc` with arguments that follow the executable name.
pub fn run<I, S, Stdout, Stderr>(args: I, stdout: &mut Stdout, stderr: &mut Stderr) -> ExitStatus
where
    I: IntoIterator<Item = S>,
    S: Into<OsString>,
    Stdout: Write + ?Sized,
    Stderr: Write + ?Sized,
{
    match run_inner(args, stdout, stderr) {
        Ok(status) => status,
        Err(_) => ExitStatus::OutputError,
    }
}

fn run_inner<I, S, Stdout, Stderr>(
    args: I,
    stdout: &mut Stdout,
    stderr: &mut Stderr,
) -> io::Result<ExitStatus>
where
    I: IntoIterator<Item = S>,
    S: Into<OsString>,
    Stdout: Write + ?Sized,
    Stderr: Write + ?Sized,
{
    let arguments: Vec<OsString> = args.into_iter().map(Into::into).collect();
    let Some(command_argument) = arguments.first() else {
        return usage_error(stderr, "missing command");
    };
    let Some(command) = Command::parse(command_argument) else {
        return usage_error(
            stderr,
            &format!("unknown command `{}`", command_argument.to_string_lossy()),
        );
    };
    let Some(source_argument) = arguments.get(1) else {
        return usage_error(
            stderr,
            &format!(
                "missing source file for `{}`",
                command_argument.to_string_lossy()
            ),
        );
    };

    let source = Path::new(source_argument);
    let output = match command {
        Command::Build => match parse_build_output(&arguments, source, stderr)? {
            Ok(output) => Some(output),
            Err(status) => return Ok(status),
        },
        _ => {
            if let Some(unexpected) = arguments.get(2) {
                return usage_error(
                    stderr,
                    &format!("unexpected argument `{}`", unexpected.to_string_lossy()),
                );
            }
            None
        }
    };
    compile(command, source, output.as_deref(), stdout, stderr)
}

fn parse_build_output<Stderr>(
    arguments: &[OsString],
    source: &Path,
    stderr: &mut Stderr,
) -> io::Result<Result<PathBuf, ExitStatus>>
where
    Stderr: Write + ?Sized,
{
    let requested = match arguments.len() {
        2 => default_output(source),
        4 if arguments[2] == OsStr::new("-o") => PathBuf::from(&arguments[3]),
        3 if arguments[2] == OsStr::new("-o") => {
            return usage_error(stderr, "missing output path after `-o`").map(Err);
        }
        _ => {
            let unexpected = arguments
                .get(2)
                .map_or_else(|| "argument".into(), |value| value.to_string_lossy());
            return usage_error(stderr, &format!("unexpected {unexpected}")).map(Err);
        }
    };
    let requested = absolute_path(&requested)?;
    if paths_are_same(source, &requested)? {
        usage_error(stderr, "source and native output paths must differ").map(Err)
    } else {
        Ok(Ok(requested))
    }
}

fn default_output(source: &Path) -> PathBuf {
    if std::env::consts::EXE_EXTENSION.is_empty() {
        if source.extension().is_some() {
            source.with_extension("")
        } else {
            // An extensionless source cannot map to itself. `.out` keeps the
            // default deterministic without replacing the input on Unix.
            source.with_extension("out")
        }
    } else {
        source.with_extension(std::env::consts::EXE_EXTENSION)
    }
}

fn absolute_path(path: &Path) -> io::Result<PathBuf> {
    if path.is_absolute() {
        Ok(path.to_path_buf())
    } else {
        Ok(std::env::current_dir()?.join(path))
    }
}

fn paths_are_same(source: &Path, output: &Path) -> io::Result<bool> {
    Ok(comparable_path(source)? == comparable_path(output)?)
}

/// Resolves the longest existing prefix so aliases containing `..` and
/// symlinked directories compare correctly even when the output does not yet
/// exist.
fn comparable_path(path: &Path) -> io::Result<PathBuf> {
    let absolute = absolute_path(path)?;
    let mut cursor = absolute.as_path();
    let mut missing = Vec::<OsString>::new();
    loop {
        if let Ok(mut resolved) = std::fs::canonicalize(cursor) {
            for component in missing.iter().rev() {
                resolved.push(component);
            }
            return Ok(resolved);
        }
        let Some(name) = cursor.file_name() else {
            return Ok(absolute);
        };
        missing.push(name.to_os_string());
        let Some(parent) = cursor.parent() else {
            return Ok(absolute);
        };
        cursor = parent;
    }
}

fn usage_error<Stderr>(stderr: &mut Stderr, message: &str) -> io::Result<ExitStatus>
where
    Stderr: Write + ?Sized,
{
    writeln!(stderr, "error: {message}")?;
    writeln!(
        stderr,
        "usage: langc <check|tokens|ast|hir|mir|emit-c> FILE\n       langc build FILE [-o OUTPUT]"
    )?;
    Ok(ExitStatus::UsageError)
}

fn compile<Stdout, Stderr>(
    command: Command,
    path: &Path,
    output: Option<&Path>,
    stdout: &mut Stdout,
    stderr: &mut Stderr,
) -> io::Result<ExitStatus>
where
    Stdout: Write + ?Sized,
    Stderr: Write + ?Sized,
{
    let mut sources = SourceMap::new();
    let file_id = match sources.load(path) {
        Ok(file_id) => file_id,
        Err(error) => {
            writeln!(stderr, "error: {error}")?;
            return Ok(ExitStatus::SourceError);
        }
    };
    let Some(source) = sources.get(file_id) else {
        writeln!(stderr, "error: loaded source is unavailable")?;
        return Ok(ExitStatus::InternalError);
    };

    let lexed = lexer::lex(source);
    if command == Command::Tokens {
        stdout.write_all(lexer::dump(&lexed.tokens).as_bytes())?;
        emit_diagnostics(&sources, &lexed.diagnostics, stderr)?;
        return Ok(status_for(&lexed.diagnostics));
    }

    let parsed = parser::parse(source, &lexed.tokens);
    if command == Command::Ast {
        stdout.write_all(ast::dump(&parsed.ast).as_bytes())?;
        emit_diagnostics(&sources, &lexed.diagnostics, stderr)?;
        emit_diagnostics(&sources, &parsed.diagnostics, stderr)?;
        return Ok(status_for_many([&lexed.diagnostics, &parsed.diagnostics]));
    }

    emit_diagnostics(&sources, &lexed.diagnostics, stderr)?;
    emit_diagnostics(&sources, &parsed.diagnostics, stderr)?;
    if status_for_many([&lexed.diagnostics, &parsed.diagnostics]) != ExitStatus::Success {
        return Ok(ExitStatus::CompilationError);
    }

    let resolved = resolve::resolve(&parsed.ast);
    if let Err(errors) = resolve::validate(&resolved) {
        return internal_errors(stderr, "name resolution", &errors);
    }
    emit_diagnostics(&sources, &resolved.diagnostics, stderr)?;
    if status_for(&resolved.diagnostics) != ExitStatus::Success {
        return Ok(ExitStatus::CompilationError);
    }

    let checked = check::check(&resolved.program);
    emit_diagnostics(&sources, &checked.diagnostics, stderr)?;
    if status_for(&checked.diagnostics) != ExitStatus::Success {
        return Ok(ExitStatus::CompilationError);
    }
    if let Err(errors) = hir::validate(&checked.program) {
        return internal_errors(stderr, "typed HIR", &errors);
    }

    let lowered = mir::lower(&checked.program);
    if let Err(errors) = mir::validate(&lowered) {
        return internal_errors(stderr, "MIR", &errors);
    }

    match command {
        Command::Check => writeln!(stdout, "check succeeded")?,
        Command::Hir => stdout.write_all(hir::dump(&checked.program).as_bytes())?,
        Command::Mir => stdout.write_all(mir::dump(&lowered).as_bytes())?,
        Command::EmitC => match c_backend::emit(&lowered) {
            Ok(c) => stdout.write_all(c.as_bytes())?,
            Err(error) => {
                writeln!(
                    stderr,
                    "error: internal compiler error in C emission: {error}"
                )?;
                return Ok(ExitStatus::InternalError);
            }
        },
        Command::Build => {
            let c = match c_backend::emit(&lowered) {
                Ok(c) => c,
                Err(error) => {
                    writeln!(
                        stderr,
                        "error: internal compiler error in C emission: {error}"
                    )?;
                    return Ok(ExitStatus::InternalError);
                }
            };
            let output = output.expect("build argument parsing always supplies an output");
            if let Err(error) = toolchain::compile_c(&c, output) {
                writeln!(stderr, "error: native toolchain: {error}")?;
                return Ok(ExitStatus::ToolchainError);
            }
            writeln!(stdout, "built {}", output.display())?;
        }
        Command::Tokens | Command::Ast => unreachable!("inspection commands returned above"),
    }
    Ok(ExitStatus::Success)
}

fn internal_errors<Stderr, Error>(
    stderr: &mut Stderr,
    stage: &str,
    errors: &[Error],
) -> io::Result<ExitStatus>
where
    Stderr: Write + ?Sized,
    Error: std::fmt::Display,
{
    writeln!(
        stderr,
        "error: internal compiler invariant failed in {stage}"
    )?;
    for error in errors {
        writeln!(stderr, "  {error}")?;
    }
    Ok(ExitStatus::InternalError)
}

fn emit_diagnostics<Stderr>(
    sources: &SourceMap,
    diagnostics: &[Diagnostic],
    stderr: &mut Stderr,
) -> io::Result<()>
where
    Stderr: Write + ?Sized,
{
    let renderer = PlainRenderer::new(sources);
    for diagnostic in diagnostics {
        stderr.write_all(renderer.render(diagnostic).as_bytes())?;
    }
    Ok(())
}

fn status_for(diagnostics: &[Diagnostic]) -> ExitStatus {
    if diagnostics
        .iter()
        .any(|diagnostic| diagnostic.severity == Severity::Error)
    {
        ExitStatus::CompilationError
    } else {
        ExitStatus::Success
    }
}

fn status_for_many<const N: usize>(groups: [&[Diagnostic]; N]) -> ExitStatus {
    if groups
        .into_iter()
        .any(|diagnostics| status_for(diagnostics) == ExitStatus::CompilationError)
    {
        ExitStatus::CompilationError
    } else {
        ExitStatus::Success
    }
}

#[cfg(test)]
mod tests {
    use super::{ExitStatus, run};

    #[test]
    fn library_driver_reports_output_failures_without_exiting() {
        struct BrokenWriter;
        impl std::io::Write for BrokenWriter {
            fn write(&mut self, _buffer: &[u8]) -> std::io::Result<usize> {
                Err(std::io::Error::other("closed"))
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }

        let mut stdout = Vec::new();
        let mut stderr = BrokenWriter;
        assert_eq!(
            run(std::iter::empty::<&str>(), &mut stdout, &mut stderr),
            ExitStatus::OutputError
        );
    }

    #[test]
    fn library_driver_keeps_usage_output_deterministic() {
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let status = run(["wat", "input.lang"], &mut stdout, &mut stderr);
        assert_eq!(status, ExitStatus::UsageError);
        assert!(stdout.is_empty());
        assert_eq!(
            String::from_utf8(stderr).expect("driver emits UTF-8"),
            "error: unknown command `wat`\nusage: langc <check|tokens|ast|hir|mir|emit-c> FILE\n       langc build FILE [-o OUTPUT]\n"
        );
    }

    #[test]
    fn incomplete_build_output_option_is_a_usage_error() {
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let status = run(["build", "input.lang", "-o"], &mut stdout, &mut stderr);
        assert_eq!(status, ExitStatus::UsageError);
        assert!(stdout.is_empty());
        assert!(
            String::from_utf8(stderr)
                .unwrap()
                .starts_with("error: missing output path")
        );
    }
}
