//! Rust bootstrap compiler library.

pub mod ast;
pub mod c_backend;
pub mod check;
pub mod diagnostics;
pub mod driver;
pub mod hir;
pub mod lexer;
pub mod mir;
pub mod parser;
pub mod resolve;
pub mod source;
pub mod toolchain;
pub mod types;
