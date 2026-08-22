use std::ffi::OsString;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::check::check;
use crate::lexer::lex;
use crate::mir::{
    BasicBlock, BlockId, Constant, Function, Operand, OperandKind, Program, Terminator,
    TerminatorKind,
};
use crate::parser::parse;
use crate::resolve::FunctionId;
use crate::resolve::resolve;
use crate::source::{FileId, SourceMap, Span};
use crate::toolchain::{Compiler, CompilerKind, discover};
use crate::types::Type;

use super::emit;

static NEXT_FIXTURE: AtomicU64 = AtomicU64::new(0);

fn span() -> Span {
    Span::new(FileId::from_raw(0), 0, 0).expect("empty test span is valid")
}

fn constant_program(value: i32) -> Program {
    let span = span();
    Program {
        span,
        entry: FunctionId::from_raw(0),
        functions: vec![Function {
            id: FunctionId::from_raw(0),
            span,
            name: "main".into(),
            name_span: span,
            parameters: vec![],
            return_type: Type::I32,
            locals: vec![],
            entry: BlockId::from_raw(0),
            blocks: vec![BasicBlock {
                id: BlockId::from_raw(0),
                span,
                statements: vec![],
                terminator: Terminator {
                    span,
                    kind: TerminatorKind::Return(Some(Operand {
                        span,
                        ty: Type::I32,
                        kind: OperandKind::Constant(Constant::Integer {
                            magnitude: value.unsigned_abs().into(),
                            negative: value.is_negative(),
                        }),
                    })),
                },
            }],
        }],
    }
}

fn lower_text(text: &str) -> Program {
    let mut sources = SourceMap::new();
    let file = sources
        .add("backend.lang", text)
        .expect("valid test source");
    let source = sources.get(file).expect("inserted source");
    let lexed = lex(source);
    assert!(lexed.diagnostics.is_empty(), "{:?}", lexed.diagnostics);
    let parsed = parse(source, &lexed.tokens);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let resolved = resolve(&parsed.ast);
    assert!(
        resolved.diagnostics.is_empty(),
        "{:?}",
        resolved.diagnostics
    );
    let checked = check(&resolved.program);
    assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
    crate::mir::lower(&checked.program)
}

#[test]
fn emission_is_deterministic_and_wraps_the_language_entry() {
    let program = constant_program(42);
    let first = emit(&program).expect("valid MIR should emit");
    let second = emit(&program).expect("valid MIR should emit twice");
    assert_eq!(first, second);
    assert!(first.contains("int32_t lang_fn_0_main(void);"));
    assert!(first.contains("return ((int32_t)(INT32_C(42)));"));
    assert!(first.contains("int main(void)"));
}

#[test]
fn emitted_c_compiles_cleanly_and_runs_control_flow_algorithms() {
    let program = lower_text(
        "fn fibonacci(n: i32) -> i32 {\n\
             if n <= 1 { return n; }\n\
             let mut previous = 0; let mut current = 1; let mut index = 2;\n\
             while index <= n {\n\
                 let next = previous + current;\n\
                 previous = current; current = next; index += 1;\n\
             }\n\
             current\n\
         }\n\
         fn factorial(n: i32) -> i32 {\n\
             let mut value = 1; let mut index = 2;\n\
             while index <= n { value *= index; index += 1; }\n\
             value\n\
         }\n\
         fn sum(n: i32) -> i32 {\n\
             let mut total = 0; let mut index = 1;\n\
             while index <= n { total += index; index += 1; }\n\
             total\n\
         }\n\
         fn prime(n: i32) -> bool {\n\
             if n < 2 { return false; }\n\
             let mut divisor = 2;\n\
             while divisor <= n / divisor {\n\
                 if n % divisor == 0 { return false; }\n\
                 divisor += 1;\n\
             }\n\
             true\n\
         }\n\
         fn main() -> i32 {\n\
             if fibonacci(10) == 55 && factorial(5) == 120\n\
                 && sum(10) == 55 && prime(29) { 0 } else { 1 }\n\
         }",
    );
    let c = emit(&program).expect("algorithm MIR should emit");
    let Some(binary) = compile_with_warnings(&c, "algorithms") else {
        return;
    };
    let status = Command::new(&binary).status().expect("run emitted program");
    assert!(status.success(), "algorithm executable returned {status}");
    cleanup_fixture(binary);
}

#[test]
fn dynamic_signed_overflow_traps_before_c_overflow() {
    let program = lower_text(
        "fn add(left: i8, right: i8) -> i8 { left + right }\n\
         fn main() -> i32 {\n\
             let left: i8 = 127; let right: i8 = 1;\n\
             add(left, right);\n\
             0\n\
         }",
    );
    let c = emit(&program).expect("overflow fixture should emit");
    assert!(c.contains("b > 0 && a > (int8_t)(INT8_MAX - b)"));
    let Some(binary) = compile_with_warnings(&c, "overflow") else {
        return;
    };
    let output = Command::new(&binary)
        .output()
        .expect("run overflow executable");
    assert!(
        !output.status.success(),
        "overflow should terminate abnormally"
    );
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("integer overflow in `+` for i8"),
        "unexpected stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    cleanup_fixture(binary);
}

#[test]
fn exact_signed_minima_and_float_bits_have_portable_c_spellings() {
    let program = lower_text(
        "fn identity32(value: f32) -> f32 { value }\n\
         fn identity64(value: f64) -> f64 { value }\n\
         fn main() -> i32 {\n\
             let minimum: i64 = -9223372036854775808;\n\
             let single: f32 = 1.5; let double: f64 = 2.25;\n\
             if minimum < 0 && identity32(single) == 1.5\n\
                 && identity64(double) == 2.25 { 0 } else { 1 }\n\
         }",
    );
    let c = emit(&program).expect("scalar constants should emit");
    assert!(c.contains("INT64_MIN"));
    assert!(c.contains("lang_f32_from_bits(UINT32_C(0x3FC00000))"));
    assert!(c.contains("lang_f64_from_bits(UINT64_C(0x4002000000000000))"));
    let Some(binary) = compile_with_warnings(&c, "constants") else {
        return;
    };
    let status = Command::new(&binary)
        .status()
        .expect("run constants program");
    assert!(status.success(), "constant executable returned {status}");
    cleanup_fixture(binary);
}

#[test]
fn every_integer_type_and_checked_operation_emits_warning_clean_c() {
    let mut source = String::new();
    for ty in ["i8", "i16", "i32", "i64", "isize"] {
        source.push_str(&format!(
            "fn signed_{ty}(a: {ty}, b: {ty}) -> {ty} {{\n\
                 let mut value = a;\n\
                 value += b; value -= b; value *= b; value /= b;\n\
                 let remainder = value % b;\n\
                 -remainder\n\
             }}\n"
        ));
    }
    for ty in ["u8", "u16", "u32", "u64", "usize"] {
        source.push_str(&format!(
            "fn unsigned_{ty}(a: {ty}, b: {ty}) -> {ty} {{\n\
                 let mut value = a;\n\
                 value += b; value -= b; value *= b; value /= b;\n\
                 value % b\n\
             }}\n"
        ));
    }
    source.push_str("fn main() -> i32 { 0 }");

    let c = emit(&lower_text(&source)).expect("all checked operations should emit");
    for ty in [
        "i8", "i16", "i32", "i64", "isize", "u8", "u16", "u32", "u64", "usize",
    ] {
        for op in ["add", "sub", "mul", "div", "rem"] {
            assert!(
                c.contains(&format!("lang_checked_{op}_{ty}")),
                "missing {op} helper for {ty}"
            );
        }
    }
    for ty in ["i8", "i16", "i32", "i64", "isize"] {
        assert!(c.contains(&format!("lang_checked_neg_{ty}")));
    }
    let Some(binary) = compile_with_warnings(&c, "all-checked-helpers") else {
        return;
    };
    let status = Command::new(&binary).status().expect("run helper program");
    assert!(status.success(), "helper executable returned {status}");
    cleanup_fixture(binary);
}

fn compile_with_warnings(source: &str, suffix: &str) -> Option<PathBuf> {
    let compiler = discover().ok()?;
    let serial = NEXT_FIXTURE.fetch_add(1, Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!(
        "langc-c-backend-test-{}-{serial}-{suffix}",
        std::process::id()
    ));
    fs::create_dir(&root).expect("create backend test directory");
    let c_path = root.join("program.c");
    let binary = root.join(executable_name("program"));
    fs::write(&c_path, source).expect("write emitted C");

    let mut command = compiler_command(&compiler);
    match compiler.kind() {
        CompilerKind::GnuLike => {
            command
                .arg("-std=c11")
                .arg("-Wall")
                .arg("-Wextra")
                .arg("-Wpedantic")
                .arg("-Werror")
                .arg(&c_path)
                .arg("-o")
                .arg(&binary);
        }
        CompilerKind::Msvc => {
            let object = root.join("program.obj");
            command
                .arg("/nologo")
                .arg("/TC")
                .arg("/std:c11")
                .arg("/utf-8")
                .arg("/W4")
                .arg("/WX")
                .arg(&c_path)
                .arg(format!("/Fo:{}", object.display()))
                .arg(format!("/Fe:{}", binary.display()));
        }
    }
    let output = command.output().expect("start discovered C compiler");
    assert!(
        output.status.success(),
        "generated C did not compile cleanly with {}:\n{}\n{}",
        compiler.program().display(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    Some(binary)
}

fn compiler_command(compiler: &Compiler) -> Command {
    let mut command = Command::new(compiler.program());
    if let Some(directory) = compiler.program().parent().filter(|path| path.is_dir()) {
        let mut paths = vec![directory.to_path_buf()];
        if let Some(existing) = std::env::var_os("PATH") {
            paths.extend(std::env::split_paths(&existing));
        }
        if let Ok(joined) = std::env::join_paths(paths) {
            command.env("PATH", joined);
        }
    }
    command
}

fn cleanup_fixture(binary: PathBuf) {
    if let Some(root) = binary.parent() {
        let _ = fs::remove_file(&binary);
        let _ = fs::remove_dir_all(root);
    }
}

fn executable_name(stem: &str) -> OsString {
    if cfg!(windows) {
        format!("{stem}.exe").into()
    } else {
        stem.into()
    }
}
