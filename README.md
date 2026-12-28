# Language Compiler

This repository contains the Rust Stage-0 compiler described by the
`self_hosting_first_language_master_plan.md` execution plan.

Phase v0.1 compiles the scalar procedural language through the complete
Stage-0 pipeline: source, tokens, AST, name resolution, typed HIR, CFG MIR,
portable C11, and a system C compiler. The resulting executable preserves
left-to-right evaluation and checked integer arithmetic.

## Verify

```text
./scripts/test.ps1
```

On POSIX systems, run `sh ./scripts/test.sh`. Both scripts apply formatting and
strict lint gates before executing every workspace test target.

## Commands

```text
langc check <file.lang>
langc tokens <file.lang>
langc ast <file.lang>
langc hir <file.lang>
langc mir <file.lang>
langc emit-c <file.lang>
langc build <file.lang> [-o <executable>]
```

`langc build` discovers a native C compiler from `LANGC_CC`, `CC`, or the
supported host toolchains. The executable entry point is exactly
`fn main() -> i32`.

## License

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT license ([LICENSE-MIT](LICENSE-MIT))

at your option.

### Contribution

Unless you explicitly state otherwise, any contribution intentionally submitted
for inclusion in the work by you, as defined in the Apache-2.0 license, shall be
dual licensed as above, without any additional terms or conditions.
