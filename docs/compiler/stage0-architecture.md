# Stage-0 Compiler Architecture

Status: Gate A front end extended by the Gate B v0.1 semantic pipeline.

## Pipeline and phase boundary

The compiler has one permitted pipeline:

```text
UTF-8 source
  -> SourceMap
  -> Lexer
  -> token stream
  -> Parser
  -> owned AST
  -> name resolution
  -> typed HIR
  -> control-flow MIR
  -> portable C11
  -> native system compiler
```

`langc tokens`, `langc ast`, `langc hir`, `langc mir`, and `langc emit-c`
expose deterministic inspection boundaries. `langc check` validates the full
semantic and MIR pipeline without invoking the host toolchain. `langc build`
alone continues through C emission and native compilation. No command bypasses
an intermediate representation.

Phase v0.0 ended at the owned AST. That boundary remains immutable: resolution
produces a separate representation instead of attaching semantic state to AST
nodes.

## Semantic pipeline

Name resolution predeclares top-level functions, assigns dense stable function
and local identities, and reconstructs lexical scopes. A `let` initializer is
resolved before its new binding enters scope. The resolved boundary has an
explicit structural and clean-program validator.

Type checking lowers resolved syntax into typed HIR. HIR contains direct
function and local identities, normalized typed constants, validated mutable
assignment places, and exact expression/block types. Raw source names and
parser-only grouping do not survive as semantic lookup mechanisms. `Unit` and
`Never` are internal flow types and cannot be named or stored by source code.

MIR is a typed three-address control-flow graph. Basic blocks have explicit
terminators; calls, assignments, branches, loops, returns, and short-circuit
Boolean operations are structural. Checked integer operations remain explicit
MIR operations. Operand and argument values are frozen in source order before
later side effects, so generated C never relies on C operand or argument
evaluation order. A dataflow validator rejects invalid IDs, edges, types,
returns, calls, uninitialized uses, and reachable `Unreachable` terminators.

The C backend consumes MIR only. It emits readable C11, fixed-width and
pointer-width standard integer types, exact floating constants, checked integer
helpers that test bounds before signed operations, and a small C `main` wrapper.
The toolchain layer invokes a discovered compiler directly without a shell and
reports its captured diagnostics through a distinct driver status.

## Source identity and spans

`SourceMap` owns validated UTF-8 source text. Each insertion receives a compact `u32` `FileId` in source-map order. IDs increase monotonically, are never reused or mutated, remain stable for the lifetime of that map, and are opaque at call sites. A source is rejected before insertion if it is invalid UTF-8 or longer than `u32::MAX` bytes.

A `Span` is a `FileId` plus a half-open byte range `[start, end)`. This gives the following invariants:

- offsets are boundaries in the referenced UTF-8 source,
- `start <= end <= source.len()`,
- offsets fit in `u32`,
- empty spans are valid insertion points,
- adjacent spans compose without off-by-one adjustment,
- merging spans from different files is rejected; merging same-file spans produces their smallest covering span,
- line and column numbers are presentation data, not compiler identity.

Only UTF-8 character boundaries, including end of file, are valid locations. The source manager owns line-start indexes and performs byte-offset to line/column conversion. User-facing lines and columns are one-based; columns count Unicode scalar values, with each tab counting as one column. Both LF and CRLF are line terminators, CRLF counts as a single terminator, and returned line text/ranges exclude terminators. A trailing line terminator exposes a final empty line. Internal compiler layers exchange `Span`, never preformatted locations or borrowed path strings.

## Lexer contract

The lexer is a forward-only scanner with minimal semantic knowledge. Every token carries its exact source span. It recognizes the lexical forms in the language constitution, emits a distinguished end-of-file token with an empty span at the source length, and reports malformed input as structured diagnostics.

Error paths must consume input or terminate. Invalid input may produce an error token when retaining it helps inspection, but the lexer must never loop or panic on ordinary source bytes.

The bootstrap enforces finite implementation resource limits: nested comments
are capped at 1,024 levels and recursive syntax at 128 levels. Exceeding either
limit is a located diagnostic, never an ordinary process crash. These are
Stage-0 implementation limits rather than language semantic promises.

The same protection caps a file at 1,024 expression nodes. This conservative
bootstrap limit bounds recursively owned/dumped AST depth on small process
stacks; it may be raised after an iterative arena representation exists.

## Parser architecture

The parser is hand-written:

- recursive descent handles source files, declarations, parameters, blocks, and statements;
- a Pratt parser handles prefix, infix, postfix, and precedence relationships for expressions;
- parsing consumes tokens and produces syntax only; it performs no lookup, typing, constant evaluation, or lowering.

The parser cursor obeys a progress invariant: every successful parse consumes the construct, and every recovery path either consumes at least one token or is already positioned at a documented synchronization token.

### Recovery boundaries

Top-level declaration recovery is mandatory. After a declaration error, the parser records the diagnostic and synchronizes at the next `fn` token at brace depth zero or at end of file. A malformed declaration therefore does not hide independent declarations that follow it.

Within a block, `;` and `}` may be used as local synchronization points when this is unambiguous. Local recovery is best effort in v0.0; it must not compromise the top-level progress guarantee. Synthetic missing tokens may be represented only in parser control flow—the AST must not pretend malformed source was valid.

## AST ownership model

The AST is an owned tree. Nodes own their child collections and semantic spellings such as identifier text. Nodes do not borrow source text or the token buffer. Every syntax node carries a covering `Span`; leaf spans retain the exact token location.

This model deliberately keeps the AST free of source-lifetime plumbing, arenas, global node registries, and premature stable node IDs. The `SourceMap` remains available beside the AST for diagnostics and dumps. v0.1 resolution produces separate symbol IDs and typed HIR rather than mutating the AST into a semantic IR.

AST dumps are deterministic and include enough spelling and span information to inspect parser behavior. They are a testing/debugging format, not a stable serialization or public ABI.

## Diagnostic representation

Diagnostics are data, separate from rendering. A diagnostic contains:

- a compiler-owned code,
- a severity,
- a message,
- a primary source span and label when source is available,
- zero or more secondary span labels,
- zero or more notes.

The producer does not print directly. The driver collects diagnostics and a renderer combines them with `SourceMap` data. Output order and plain-text rendering must be deterministic so malformed-input and golden tests are stable. Human-readable wording may evolve before v1.0; tests should still assert the diagnostic category and source location.

Syntax errors always carry a source location, including unexpected end of file via the empty EOF span. Failures that occur before a file enters `SourceMap`, such as an unreadable path or invalid UTF-8, are driver/source-load diagnostics and may identify the path instead of a `Span`.

## Historical Gate A invariants

Gate A was closed before post-AST work began. At that checkpoint, evidence
showed all of the following:

1. malformed source terminates without an ordinary compiler panic;
2. every lexical and syntax error has a location;
3. token and AST dumps are deterministic and inspectable;
4. a bad declaration does not prevent parsing a later declaration;
5. the entire workspace test suite passes with one command;
6. no post-AST compiler layer or deferred language feature had been introduced.

The subsequent Gate B authorization introduced only the post-AST layers
described above. Deferred language features remain absent.
