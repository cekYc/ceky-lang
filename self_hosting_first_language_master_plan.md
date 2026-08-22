# Self-Hosting-First Programming Language — Master Development Plan

> **Status:** Architecture / Execution Plan  
> **Primary goal:** Reach self-hosting as early as possible without compromising the long-term design ceiling.  
> **Secondary goals:** Native performance, low syntactic noise, systems-level control, broad applicability, predictable semantics, strong tooling foundations.  
> **Intended reader:** Senior compiler / systems / language engineer joining the project without prior context.

---

## 0. How to Use This Document

This document is intentionally structured so it can be reviewed **piece by piece** without losing the whole design.

A reviewer should be able to:

1. Read only the **Project Constitution** and understand what the language is trying to become.
2. Read only one **Development Phase** and know:
   - what already exists,
   - what must be implemented,
   - what must explicitly *not* be implemented yet,
   - what tests are required,
   - what the next phase depends on.
3. Read the **Compiler Architecture** section and understand how Stage-0 becomes Stage-1 and eventually a production compiler.
4. Read the **Language Roadmap** and understand when users gain each class of capability.
5. Read the **Acceptance Gates** and determine whether a version is allowed to advance.
6. Read the **Risk Register** and understand which attractive ideas are intentionally postponed.

This plan should be treated as the project’s **technical memory**.  
When implementation pressure creates a temptation to “just add one more feature,” this document is the reference used to decide whether that feature belongs now, later, or never.

---

# 1. Executive Summary

The language is designed around one central strategic decision:

> **Self-hosting is not the final milestone. It is the first major milestone.**

The initial compiler is a deliberately small **Stage-0 compiler written in Rust**.

Stage-0 will:

- lex,
- parse,
- resolve names,
- type-check,
- lower into a small intermediate representation,
- generate portable C,
- delegate machine-code generation and linking to the system C toolchain.

The language itself will initially contain only the features necessary to write a real compiler safely and productively.

The intended bootstrap sequence is:

```text
language source
    │
    ▼
Stage-0 compiler (Rust)
    │
    ▼
C source
    │
    ▼
system C compiler
    │
    ▼
native executable
```

Once the language is capable of expressing its own compiler:

```text
Stage-0 (Rust)
    │
    │ compiles compiler written in the new language
    ▼
Stage-1
    │
    │ compiles the same compiler source
    ▼
Stage-2
    │
    │ compiles the same compiler source again
    ▼
Stage-3
```

The project reaches practical self-hosting when:

1. Stage-1 can compile the compiler.
2. Stage-2 can compile the compiler.
3. Stage-2 and Stage-3 are semantically equivalent.
4. The Rust Stage-0 compiler is no longer required for day-to-day compiler development.
5. Rust Stage-0 remains as the **bootstrap seed**, not the main implementation.

Only after this point should the project aggressively pursue:

- native code generation,
- advanced optimization,
- traits/interfaces,
- async,
- compile-time execution,
- advanced borrow analysis,
- macros/metaprogramming,
- SIMD,
- GPU support,
- package ecosystem,
- incremental compilation,
- sophisticated language tooling.

---

# 2. Product Vision

The language should eventually occupy the following design space:

```text
        HIGH-LEVEL EXPRESSIVENESS
                  ▲
                  │
                  │
                  │
simple syntax ────┼──── explicit systems control
                  │
                  │
                  │
                  ▼
          NATIVE PERFORMANCE
```

The intended personality of the language:

> **A statically typed, expression-oriented, ownership-based native language with zero-cost abstractions and explicit access to low-level control.**

From the user’s perspective:

> **Easy to read, difficult to misuse accidentally, but never artificially prevented from doing low-level work.**

The language should eventually be suitable for:

- compilers,
- operating systems,
- kernels,
- embedded systems,
- game engines,
- graphics,
- high-performance servers,
- command-line tools,
- databases,
- desktop software,
- networking software,
- WebAssembly,
- application backends,
- native libraries,
- tooling.

No single runtime model may prevent these domains.

---

# 3. Core Project Priorities

Priority order matters.

When two goals conflict, prefer the higher-ranked goal.

## P0 — Correct Semantics

Undefined or ambiguous semantics are more damaging than missing features.

## P1 — Early Self-Hosting

Do not implement features that are unnecessary for self-hosting unless they eliminate a major architectural dead-end.

## P2 — Predictable Native Performance

The user should be able to understand where allocations, copies, dynamic dispatch, synchronization, and other meaningful costs occur.

## P3 — Low Cognitive Syntax Cost

The language should minimize mental overhead, not merely character count.

## P4 — Systems-Level Control

Raw pointers, custom allocation, explicit layout, FFI, atomics, SIMD, and unsafe operations must remain possible.

## P5 — High-Level Expressiveness

Generics, algebraic data types, pattern matching, expressive errors, iterators, and functional composition should exist without forcing a managed runtime.

## P6 — Broad Platform Reach

The architecture must not assume:

- one operating system,
- one linker,
- one CPU architecture,
- one garbage collector,
- one VM,
- one backend.

---

# 4. Non-Goals for the Bootstrap Era

The following are intentionally **not** bootstrap requirements:

- a package registry,
- IDE-quality autocomplete,
- async/await,
- reflection,
- runtime garbage collection,
- object-oriented inheritance,
- classes as the primary abstraction,
- JIT compilation,
- a custom linker,
- a custom assembler,
- a full LLVM-quality optimizer,
- compile-time reflection,
- procedural macros,
- hygienic macro systems,
- GPU programming,
- automatic distributed computing,
- advanced trait specialization,
- effect systems,
- dependent types,
- borrow-checker completeness comparable to mature Rust.

These may be valuable later.

Their exclusion is strategic, not philosophical.

---

# 5. Language Constitution

The constitution defines choices that should not change casually.

Any change to a constitutional item requires an RFC and must document migration impact.

---

## 5.1 Compilation Model

The language is:

- statically typed,
- ahead-of-time compiled by default,
- native-first,
- capable of freestanding compilation,
- capable of operating without a mandatory garbage collector,
- capable of operating without a mandatory VM,
- capable of operating without a mandatory runtime.

Initial compilation path:

```text
Source
  ↓
Lexer
  ↓
Parser
  ↓
AST
  ↓
Name Resolution
  ↓
Typed HIR
  ↓
MIR
  ↓
C Backend
  ↓
C Compiler
  ↓
Native Binary
```

Future compilation path:

```text
                   ┌─ C
                   ├─ LLVM
MIR / Lower IR ────┼─ Cranelift-like backend
                   ├─ WASM
                   └─ custom native backend
```

---

## 5.2 Type System

The baseline type system is:

- static,
- nominal for structs/enums,
- generic,
- non-null by default,
- expression-oriented,
- algebraic-data-type friendly.

Initial primitive types:

```text
i8   i16   i32   i64
u8   u16   u32   u64
isize usize
f32  f64
bool
```

Potential later primitive additions:

```text
i128 u128
char
platform-specific vector types
```

Do not add primitive types unless their semantics are exact.

---

## 5.3 Mutability

Bindings are immutable by default.

```text
let x = 10
```

Mutable binding:

```text
let mut x = 10
x += 1
```

Default immutability reduces accidental state complexity.

---

## 5.4 Functions

Baseline syntax:

```text
fn add(a: i32, b: i32) -> i32 {
    a + b
}
```

The final expression may provide the return value.

Explicit return remains valid:

```text
fn add(a: i32, b: i32) -> i32 {
    return a + b
}
```

Do not make implicit control flow difficult to see.

---

## 5.5 Expressions

Prefer expression semantics where they simplify composition.

Example:

```text
let max = if a > b {
    a
} else {
    b
}
```

The language should avoid an arbitrary split between “statement versions” and “expression versions” of the same construct.

---

## 5.6 Nullability

There is no untyped universal `null` for ordinary safe values.

Optional values use:

```text
Option[T]
```

Example:

```text
enum Option[T] {
    Some(T)
    None
}
```

Raw pointers may support a null representation where required for ABI or systems programming.

---

## 5.7 Errors

Recoverable errors are values.

Baseline representation:

```text
enum Result[T, E] {
    Ok(T)
    Err(E)
}
```

Propagation syntax:

```text
let source = fs.read(path)?
```

The language should not require an exception runtime.

Potential unrecoverable errors:

- explicit panic/abort,
- process termination,
- compiler-inserted trap for violated unsafe invariants.

Exact panic semantics must be specified before v1.0.

---

## 5.8 Ownership

The language uses ownership and move semantics for non-trivial owned values.

Conceptually:

```text
let a = User(...)
let b = a
```

After the move:

```text
b owns the value
a is no longer usable
```

Copyable primitives and explicitly copyable types may duplicate instead.

---

## 5.9 References

Safe shared reference:

```text
&T
```

Safe mutable reference:

```text
&mut T
```

Raw pointer:

```text
*T
```

Unsafe dereference or equivalent low-level operations must require an explicit unsafe context.

---

## 5.10 Lifetime Strategy

Bootstrap requirement:

> **Do not require explicit lifetime syntax for ordinary code.**

Initial borrow checking may be deliberately conservative.

The compiler is allowed to reject safe-but-complex programs during early versions.

Never silently accept memory-unsafe code merely to improve ergonomics.

Lifetime expressiveness can be expanded after self-hosting.

---

## 5.11 Unsafe

Unsafe exists because the language targets systems programming.

Example:

```text
unsafe {
    // raw pointer operations
}
```

Unsafe means:

> The compiler stops proving a specific set of safety invariants inside this region.

Unsafe must not mean:

> All semantics are disabled.

Type checking and ordinary structural validation should still occur.

---

## 5.12 Data Structures

Struct:

```text
struct Token {
    kind: TokenKind
    start: usize
    end: usize
}
```

Enum:

```text
enum TokenKind {
    Identifier
    Number
    Plus
    Minus
    Eof
}
```

Payload enum:

```text
enum Value {
    Int(i64)
    Float(f64)
    Bool(bool)
}
```

---

## 5.13 Pattern Matching

Baseline:

```text
match value {
    Int(n)   => use_int(n)
    Float(n) => use_float(n)
    Bool(b)  => use_bool(b)
}
```

The compiler should eventually verify exhaustiveness.

Bootstrap implementation may begin with restricted patterns.

---

## 5.14 Generics

Generic syntax:

```text
struct Vec[T] {
    ptr: *T
    len: usize
    cap: usize
}
```

Initial implementation strategy:

> monomorphization.

This keeps execution predictable and avoids mandatory runtime type metadata.

---

## 5.15 Dynamic Dispatch

Dynamic dispatch must be explicit.

Static dispatch should remain the default.

Future direction:

```text
fn hash_value[T: Hash](x: T) -> u64
```

vs.

```text
dyn Hash
```

Exact trait syntax is postponed until after self-hosting.

---

## 5.16 Memory Allocation

Heap allocation is not assumed to exist universally.

The compiler and standard library must permit:

- stack-only programs,
- user-supplied allocators,
- arena allocators,
- system allocators,
- embedded/freestanding environments.

The compiler must not secretly allocate in common language constructs unless explicitly specified.

---

## 5.17 Runtime

Mandatory runtime footprint should be near-zero.

Runtime functionality should be opt-in and modular.

Possible runtime components:

- panic support,
- startup support,
- thread support,
- async executor,
- allocator integration.

Freestanding mode must be capable of excluding them.

---

## 5.18 ABI and FFI

C interoperability is a bootstrap priority.

Required capabilities before self-hosting:

- calling C functions,
- exposing functions with C ABI,
- representing C-compatible structs where necessary,
- basic pointer conversion,
- linking external libraries.

Example conceptual syntax:

```text
extern "C" fn malloc(size: usize) -> *u8
```

Exact syntax may change.

---

## 5.19 Modules

Modules must be simple enough for the compiler itself.

Required bootstrap functionality:

- file/module identity,
- importing symbols,
- exporting symbols,
- detecting duplicate declarations,
- detecting unresolved imports,
- avoiding accidental global namespace pollution.

Do not build a package manager into the module system.

---

# 6. Syntax Design Rules

The syntax goal is not minimum characters.

The goal is:

> **Minimum cognitive noise per unit of semantic information.**

Use these rules when evaluating syntax.

---

## Rule S1 — One Canonical Form

Avoid multiple equivalent spellings for ordinary operations.

Bad long-term direction:

```text
function foo()
fn foo()
def foo()
```

There should be one normal function declaration form.

---

## Rule S2 — Costs Should Be Visible

Operations with potentially important runtime cost should not masquerade as trivial operations.

Examples that should remain distinguishable:

- clone vs move,
- dynamic dispatch vs static dispatch,
- heap allocation vs stack construction,
- blocking vs async behavior.

---

## Rule S3 — Common Safe Code Should Be Short

Safety should not require ceremonial boilerplate.

---

## Rule S4 — Rare Dangerous Code May Be Verbose

Unsafe operations may deliberately carry syntactic friction.

---

## Rule S5 — Parsing Should Stay Deterministic

Avoid grammar tricks that make tooling or parsing significantly more difficult without substantial ergonomic benefit.

---

## Rule S6 — Formatting Should Be Stable

Do not make semantic meaning depend heavily on arbitrary formatting if avoidable.

An official formatter should eventually be authoritative.

---

# 7. Compiler Architecture

The compiler must be designed for replacement and growth.

Avoid implementing Stage-0 as a monolithic prototype.

Recommended architecture:

```text
src/
├── driver/
├── diagnostics/
├── source/
├── lexer/
├── parser/
├── ast/
├── resolve/
├── types/
├── hir/
├── check/
├── mir/
├── codegen/
│   └── c/
└── platform/
```

---

## 7.1 Source Manager

Responsibilities:

- source file loading,
- stable file IDs,
- byte offsets,
- line/column mapping,
- source spans,
- UTF-8 validation strategy.

All diagnostics should use source spans rather than raw string messages with ad-hoc locations.

---

## 7.2 Lexer

Responsibilities:

- tokenization,
- comments,
- identifiers,
- literals,
- punctuation,
- keywords,
- source spans.

The lexer should contain minimal semantic logic.

Tests must cover:

- empty source,
- whitespace,
- Unicode identifiers if supported,
- malformed numbers,
- unterminated strings,
- unterminated comments,
- boundary cases,
- invalid bytes if relevant.

---

## 7.3 Parser

Preferred strategy for early versions:

- hand-written recursive descent for declarations/statements,
- Pratt parser or precedence-climbing parser for expressions.

Why:

- easy to bootstrap,
- easy to port into the language,
- excellent diagnostics potential,
- no dependency on parser-generator infrastructure.

The parser produces an AST.

It should not perform type checking.

---

## 7.4 AST

AST represents source syntax.

It should preserve enough source structure for:

- diagnostics,
- semantic analysis,
- future formatter tooling.

Do not directly codegen from AST.

---

## 7.5 Name Resolution

Responsibilities:

- lexical scopes,
- module scopes,
- symbol tables,
- duplicate definitions,
- unresolved symbols,
- import resolution.

Resolution should assign stable internal symbol IDs.

Later passes should not repeatedly perform string-based lookup.

---

## 7.6 HIR

HIR removes syntax-level complexity.

Examples:

- normalize alternate surface constructs,
- resolve identifiers to symbol IDs,
- desugar simple loops,
- normalize method-like syntax if introduced later.

Typed HIR is a strong boundary between frontend and lower compiler layers.

---

## 7.7 Type Checker

Responsibilities:

- expression types,
- function signatures,
- assignment compatibility,
- generic instantiation,
- match branch compatibility,
- return checking,
- ownership-related constraints where implemented.

Do not overload the type checker with every semantic responsibility.

---

## 7.8 MIR

MIR should be small and compiler-oriented.

Possible conceptual instructions:

```text
assign
move
copy
call
branch
jump
return
load
store
address_of
construct
field
index
drop
```

MIR is where control flow should become explicit.

Example:

```text
if condition {
    foo()
} else {
    bar()
}
```

becomes basic blocks.

MIR should eventually become the main input for:

- ownership validation,
- optimizations,
- C codegen,
- native codegen.

---

## 7.9 C Backend

The C backend is a strategic bootstrap backend.

It is not expected to express every future language feature forever.

Responsibilities:

- emit valid portable-enough C,
- preserve language semantics,
- produce debuggable output,
- integrate with clang/gcc/MSVC-compatible paths where practical,
- map types predictably,
- emit symbol names safely.

Do not attempt heroic optimization here.

The external C compiler is the initial optimization and machine-code backend.

---

# 8. Two Parallel Roadmaps

Every project meeting must distinguish these two roadmaps.

## 8.1 Language Roadmap

Answers:

> What programs can users express?

## 8.2 Compiler Roadmap

Answers:

> How independently can the compiler build and maintain itself?

A version may be early in the language roadmap but advanced in the compiler roadmap.

This is desirable.

---

# 9. Version Overview

| Version | Main Language Capability | Compiler Milestone | User Can Build |
|---|---|---|---|
| v0.0 | grammar skeleton | source → tokens/AST | nothing useful yet |
| v0.1 | primitives, functions, control flow | basic type-check + C codegen | algorithms |
| v0.2 | structs, enums, arrays, slices, match | real frontend | lexer/parser tools |
| v0.3 | modules, pointers, references, allocation, FFI | multi-file builds | systems utilities |
| v0.4 | generics, Option, Result, collections | compiler-complete subset | full compiler |
| v0.5 | same language subset stabilized | **self-hosting** | compiler builds itself |
| v0.6 | lower IR / native backend foundations | C backend no longer strategic dependency | high-performance native |
| v0.7 | traits/interfaces, closures, richer generics | stronger semantic engine | larger applications |
| v0.8 | threads, atomics, async, SIMD | concurrency/runtime maturity | servers, engines |
| v0.9 | WASM, freestanding polish, package/build tooling | ecosystem readiness | multi-target software |
| v1.0 | semantic freeze | production compiler | production use |

---

# 10. Phase v0.0 — Compiler Skeleton

## Objective

Create a compiler pipeline that can reliably process source files even though the language itself is not yet useful.

## Must Exist Before Starting

Nothing.

## Deliverables

### Language

Define:

- identifier grammar,
- keyword strategy,
- numeric literal grammar,
- comments,
- punctuation,
- basic block syntax,
- function declaration skeleton.

### Compiler

Implement:

- command-line driver,
- source manager,
- lexer,
- parser skeleton,
- AST,
- diagnostics infrastructure,
- snapshot/golden testing support.

## Required Command Shape

Example:

```text
langc check file.lang
langc ast file.lang
langc tokens file.lang
```

The exact executable name is project-defined.

## Required Tests

- lexer unit tests,
- parser unit tests,
- malformed syntax tests,
- source span tests,
- diagnostic snapshot tests.

## Exit Criteria

v0.0 is complete only if:

- malformed input never crashes the compiler under normal conditions,
- every syntax error has a source location,
- token stream is inspectable,
- AST is inspectable,
- parser recovery exists at least at declaration boundaries,
- tests run in one command.

## Do Not Add Yet

- type inference,
- generics,
- modules,
- borrow checking,
- package management,
- macros.

## Why This Phase Matters to v0.1

Every later feature relies on trustworthy spans, diagnostics, and parsing.

If source locations are bolted on later, the compiler architecture will become unnecessarily expensive to fix.

---

# 11. Phase v0.1 — First Executable Programs

## Objective

Compile basic procedural programs to native executables through C.

## Language Features

### Types

```text
i8 i16 i32 i64
u8 u16 u32 u64
isize usize
f32 f64
bool
```

### Bindings

```text
let x = 10
let mut y = 20
```

### Functions

```text
fn add(a: i32, b: i32) -> i32 {
    a + b
}
```

### Operators

Minimum:

```text
+ - * / %
== != < <= > >=
&& || !
= += -= *= /=
```

### Control Flow

```text
if
else
while
for
break
continue
return
```

`for` may initially lower to a primitive range loop.

### Blocks as Expressions

Required if practical from the start.

## Compiler Work

Implement:

- symbol tables,
- local scope resolution,
- basic type checking,
- expression typing,
- function signature validation,
- explicit lowering into HIR,
- first MIR representation,
- C backend,
- invocation of external C compiler.

## Required Example Programs

1. Fibonacci
2. Prime checker
3. Factorial
4. Iterative sum
5. Small sorting algorithm
6. Nested control flow
7. Integer overflow behavior tests
8. Floating-point smoke tests

## Semantic Decisions That Must Be Frozen Here

Before declaring v0.1 complete:

- integer overflow semantics,
- integer division semantics,
- implicit numeric conversion policy,
- truthiness policy,
- evaluation order,
- shadowing policy,
- uninitialized variable policy.

Recommended defaults:

- no general truthiness,
- no implicit integer/float coercion except tightly defined literal cases,
- deterministic evaluation order,
- no uninitialized safe locals.

## Exit Criteria

```text
source
  ↓
Stage-0
  ↓
C
  ↓
system compiler
  ↓
native binary
```

must work reliably.

## Performance Requirement

Do not optimize aggressively yet.

But emitted C must not introduce obviously unnecessary heap allocations or dynamic dispatch.

## Why This Phase Matters to v0.2

The compiler now has enough semantic infrastructure to support user-defined types.

---

# 12. Phase v0.2 — Data Modeling and Compiler-Like Programs

## Objective

Make the language capable of implementing lexers, parsers, ASTs, and similar structured software.

## Language Features

### Structs

```text
struct Token {
    kind: TokenKind
    start: usize
    end: usize
}
```

### Enums

```text
enum TokenKind {
    Identifier
    Number
    Plus
    Minus
    Eof
}
```

### Payload Enums

```text
enum Value {
    Int(i64)
    Float(f64)
    Bool(bool)
}
```

### Arrays

Fixed-size arrays.

Exact syntax must be defined.

### Slices

Non-owning view over contiguous data.

### Pattern Matching

```text
match token.kind {
    Identifier => ...
    Number     => ...
    _          => ...
}
```

### Basic Strings

At minimum:

- UTF-8 byte-backed string view or equivalent,
- string literals,
- length,
- indexing policy explicitly defined,
- comparison.

Avoid premature Unicode grapheme abstractions in the bootstrap compiler.

## Compiler Work

Implement:

- struct layouts,
- enum representation,
- payload construction,
- field access,
- indexing,
- pattern lowering,
- exhaustiveness checking if feasible,
- aggregate MIR operations.

## Required Compiler-in-Language Experiments

By the end of this phase, write in the new language:

1. a toy lexer,
2. a tiny expression parser,
3. a token enum,
4. an AST structure,
5. a simple visitor or evaluator.

These are not yet the production compiler rewrite.

They verify that the language is capable of expressing compiler code ergonomically.

## Exit Criteria

A non-trivial parser of several hundred lines must be practical to write.

If the parser implementation is dominated by workarounds, do not continue to v0.3 until the missing core abstraction is identified.

## Do Not Add Yet

- full trait system,
- async,
- reflection,
- macros.

---

# 13. Phase v0.3 — Systems Capability

## Objective

Make the language capable of implementing the infrastructure required by its own compiler.

## Language Features

### Shared References

```text
&T
```

### Mutable References

```text
&mut T
```

### Raw Pointers

```text
*T
```

### Unsafe Blocks

```text
unsafe {
    ...
}
```

### Ownership / Move Semantics

Must become explicit in the language semantics.

### Drop / Destruction

At minimum, define deterministic destruction for owned values.

Do not design an elaborate final resource model if a smaller correct model is sufficient.

### Modules

Required for a multi-file compiler.

### Imports / Exports

Keep simple and deterministic.

### C FFI

Required.

### Allocation

Provide a minimal allocation abstraction.

Potential bootstrap shape:

```text
Allocator
alloc
realloc
free
```

The compiler should not hard-code one global allocator into every feature.

### File I/O

Minimal standard library API sufficient for:

- reading source files,
- writing emitted C,
- reading configuration if necessary.

## Compiler Work

- module graph,
- multi-file resolution,
- ABI lowering,
- pointer/reference checking,
- initial move checking,
- destructor insertion,
- external link arguments,
- allocator integration.

## Borrow Checker Scope

The bootstrap checker may be conservative.

Minimum invariant:

> Safe code accepted by the compiler must not permit obvious use-after-free, invalid mutable aliasing, or use-after-move within the supported model.

It is acceptable for some safe programs to be rejected.

## Required Programs

- file copier,
- line counter,
- binary file reader,
- simple arena allocator,
- hash table experiment,
- multi-module CLI,
- C library call.

## Exit Criteria

The language is now credible as a low-level implementation language.

The self-hosted compiler should begin as an actual repository subtree after this phase.

---

# 14. Phase v0.4 — Self-Hosting Complete Language Subset

## Objective

Add only the abstractions required to write the full production compiler comfortably.

## Language Features

### Generics

```text
struct Vec[T] {
    ptr: *T
    len: usize
    cap: usize
}
```

### Generic Functions

```text
fn identity[T](x: T) -> T {
    x
}
```

### Option

```text
enum Option[T] {
    Some(T)
    None
}
```

### Result

```text
enum Result[T, E] {
    Ok(T)
    Err(E)
}
```

### Error Propagation

```text
let source = fs.read(path)?
```

### Essential Collections

Implement in standard library, not as compiler magic where possible:

- Vec
- String / owned byte string
- HashMap if the compiler needs it
- Set if required
- arena utilities if required

### Iteration

Only the minimum iteration abstraction needed for compiler ergonomics.

Do not prematurely design the final iterator trait hierarchy.

## Compiler Work

- generic instantiation,
- monomorphization,
- generic type checking,
- generic enum lowering,
- error propagation lowering,
- library support,
- robust compiler diagnostics.

## The Critical Question

At every missing feature request, ask:

> Is this required to write the compiler itself, or is it simply attractive?

If not required and not architecturally urgent, postpone it.

## Exit Criteria

A complete compiler can be written in the language without unacceptable architectural hacks.

At this point:

> **Feature freeze for self-hosting begins.**

No unrelated language features are added until v0.5 succeeds.

---

# 15. Phase v0.5 — Self-Hosting

## Objective

Replace day-to-day dependence on the Rust compiler implementation.

## Recommended Self-Hosted Compiler Layout

```text
compiler/
├── main.lang
├── driver.lang
├── diagnostics/
├── source/
├── lexer/
├── parser/
├── ast/
├── resolve/
├── types/
├── hir/
├── check/
├── mir/
└── codegen/
    └── c/
```

## Migration Strategy

Do not translate files blindly line-for-line from Rust.

For each subsystem:

1. freeze Stage-0 behavior with tests,
2. implement the subsystem in the new language,
3. compare diagnostics / AST / IR output,
4. replace dependency incrementally,
5. run differential tests.

Suggested order:

1. source manager,
2. lexer,
3. AST,
4. parser,
5. name resolution,
6. HIR,
7. type system,
8. MIR,
9. C backend,
10. driver.

## Bootstrap Procedure

### Step A

Use Stage-0:

```text
stage0 compiler/*.lang -> stage1
```

### Step B

Use Stage-1:

```text
stage1 compiler/*.lang -> stage2
```

### Step C

Use Stage-2:

```text
stage2 compiler/*.lang -> stage3
```

## Bootstrap Acceptance

Self-hosting is not proven merely because Stage-1 exists.

Required checks:

### Compiler Behavior

Stage-2 and Stage-3 must produce equivalent output for the test suite.

### Rebuild

The compiler must rebuild itself from clean source.

### Test Suite

Stage-2 compiler must compile the full conformance test suite.

### No Hidden Rust Dependency

The routine compiler development loop must not require Rust.

Allowed remaining Rust role:

- bootstrap seed,
- historical reference implementation,
- emergency recovery tool.

## Reproducibility

Bit-for-bit identical binaries are desirable but not required for initial self-hosting.

Initial requirement:

> semantic equivalence.

Later versions may pursue reproducible builds.

## Exit Criteria

The new compiler is officially the primary compiler.

---

# 16. Post-Self-Hosting Rule

Immediately after v0.5:

> **Do not celebrate by adding ten unrelated features.**

First stabilize the compiler written in its own language.

Required stabilization work:

- compile-time performance measurements,
- compiler memory profiling,
- crash handling,
- diagnostics quality,
- deterministic builds,
- test coverage,
- standard library cleanup,
- bootstrap documentation.

---

# 17. Phase v0.6 — Backend Independence and Optimization Foundations

## Objective

Stop treating C as the long-term optimization architecture.

## Work Items

### Lower-Level IR

Introduce or refine an IR suitable for:

- SSA-like optimizations,
- native lowering,
- platform-independent analysis.

Do not force SSA too early if MIR is still unstable.

### Native Backend Research

Evaluate:

- LLVM integration,
- Cranelift-like integration,
- custom machine-code backend,
- hybrid architecture.

### Keep C Backend

The C backend remains valuable for:

- portability,
- debugging,
- bootstrap fallback,
- semantic comparison.

Never remove it merely because native codegen exists.

## Initial Optimizations

Possible safe baseline:

- constant folding,
- dead code elimination,
- trivial copy propagation,
- unreachable block elimination,
- basic inlining,
- bounds-check elimination where provable.

## Performance Benchmark Suite

Create permanent benchmarks for:

- call overhead,
- loops,
- array access,
- bounds checks,
- structs,
- enums,
- generics,
- allocation,
- hash maps,
- strings,
- FFI.

Compare generated code against equivalent C/Rust/Zig-style baselines where meaningful.

---

# 18. Phase v0.7 — Abstraction Power

## Objective

Add reusable abstraction mechanisms without losing predictable cost.

Potential features:

- traits/interfaces,
- static constraints,
- explicit dynamic dispatch,
- closures,
- richer generic bounds,
- associated types if justified,
- operator protocols if justified.

## Trait Design Requirements

Before implementation, answer:

1. Is dispatch static or dynamic?
2. How is dynamic dispatch explicitly requested?
3. Is coherence enforced?
4. Can implementations conflict?
5. Are orphan-like restrictions needed?
6. How are generic constraints solved?
7. What metadata is emitted?
8. Can freestanding builds avoid RTTI?

Do not copy another language's trait model without deriving the project’s own invariants.

---

# 19. Phase v0.8 — Concurrency, Async, SIMD

## Objective

Expand into high-performance servers, engines, and parallel software.

## Threads

Need:

- thread creation,
- synchronization primitives,
- memory model,
- atomics,
- Send/Sync-equivalent safety model if appropriate.

## Atomics

Exact memory ordering semantics must be specified.

Do not invent informal concurrency semantics.

## Async

Async must not be implemented before answering:

- allocation model,
- state-machine representation,
- executor independence,
- cancellation,
- error propagation,
- pinning/self-reference implications,
- stackless vs stackful model.

Preferred principle:

> async syntax should lower to ordinary state machines and should not require one global runtime.

## SIMD

Eventually expose:

- portable vector types,
- explicit intrinsics,
- target feature detection,
- unsafe architecture-specific operations.

---

# 20. Phase v0.9 — Ecosystem and Platform Reach

## Objective

Make the language practical outside the core compiler team.

Potential work:

- package/build system,
- lockfiles,
- dependency graph,
- target triples,
- cross compilation,
- WASM backend,
- freestanding polish,
- official formatter,
- language server,
- documentation generator,
- package registry protocol,
- test runner,
- benchmark runner.

Build system design must remain separate from language semantics where possible.

---

# 21. Phase v1.0 — Semantic Stability

v1.0 does not mean “all features exist.”

It means:

> Ordinary production code should not require language rewrites every few months.

Before v1.0 freeze:

- type semantics,
- ownership,
- error model,
- integer behavior,
- layout guarantees,
- module behavior,
- generics behavior,
- FFI guarantees,
- unsafe contract,
- standard library compatibility policy

must be documented.

---

# 22. Detailed Self-Hosting Dependency Graph

```text
                          ┌──────────────┐
                          │ Source Model │
                          └──────┬───────┘
                                 │
                                 ▼
                          ┌──────────────┐
                          │    Lexer     │
                          └──────┬───────┘
                                 │
                                 ▼
                          ┌──────────────┐
                          │    Parser    │
                          └──────┬───────┘
                                 │
                                 ▼
                          ┌──────────────┐
                          │     AST      │
                          └──────┬───────┘
                                 │
                                 ▼
                     ┌──────────────────────┐
                     │   Name Resolution    │
                     └─────────┬────────────┘
                               │
                               ▼
                     ┌──────────────────────┐
                     │     Type Checker     │
                     └─────────┬────────────┘
                               │
                               ▼
                     ┌──────────────────────┐
                     │      Typed HIR       │
                     └─────────┬────────────┘
                               │
                               ▼
                     ┌──────────────────────┐
                     │        MIR           │
                     └─────────┬────────────┘
                               │
                               ▼
                     ┌──────────────────────┐
                     │      C Backend       │
                     └─────────┬────────────┘
                               │
                               ▼
                     ┌──────────────────────┐
                     │ External C Compiler  │
                     └──────────────────────┘
```

Self-hosting requires every block above to be expressible by the language.

This is why the bootstrap feature set includes:

- enums,
- structs,
- generics,
- vectors,
- strings,
- maps,
- references,
- errors,
- modules,
- file I/O.

---

# 23. Standard Library Bootstrap Strategy

The standard library must not become a second language project.

Split it into layers.

```text
std/
├── core/
├── alloc/
├── collections/
├── io/
├── fs/
└── platform/
```

## core

Must work without heap allocation where possible.

Potential contents:

- primitive traits/intrinsics,
- Option,
- Result,
- slices,
- basic memory functions.

## alloc

Allocator abstractions.

## collections

Owned dynamic containers.

## io

Streams/buffers or minimal I/O abstractions.

## fs

Filesystem utilities.

## platform

OS-specific bridges.

The compiler itself should depend on as little of `std` as practical.

---

# 24. Compiler Diagnostics Strategy

Diagnostics are a first-class compiler feature.

Every semantic subsystem should produce structured diagnostics.

Avoid:

```text
return Err("something went wrong")
```

as the internal architecture.

Prefer structured objects containing:

- error code,
- primary span,
- secondary spans,
- message,
- labels,
- notes,
- optional suggestions.

Example conceptual representation:

```text
Diagnostic {
    code
    level
    message
    primary_span
    labels[]
    notes[]
}
```

Error codes should become stable before v1.0.

---

# 25. Testing Architecture

The project requires multiple test classes.

## 25.1 Unit Tests

Subsystem-level:

- lexer,
- parser,
- type checker,
- MIR,
- ownership checker.

## 25.2 Compile-Pass Tests

Programs expected to compile.

## 25.3 Compile-Fail Tests

Programs expected to fail with a particular diagnostic category.

## 25.4 Run-Pass Tests

Programs compile and return expected output.

## 25.5 Differential Tests

Compare:

- Stage-0 vs Stage-1,
- Stage-1 vs Stage-2,
- C backend vs native backend later.

## 25.6 Golden Tests

Useful for:

- AST dumps,
- HIR dumps,
- MIR dumps,
- diagnostics,
- emitted C.

## 25.7 Fuzzing

Eventually fuzz:

- lexer,
- parser,
- malformed source,
- serialization if any,
- IR validation.

Compiler crashes on arbitrary source should be considered high-severity defects.

---

# 26. IR Validation

Every IR boundary should have a validator in debug/test builds.

Examples:

- every referenced local exists,
- block targets exist,
- type assignments are coherent,
- terminators are present,
- no impossible ownership state,
- no duplicate symbol IDs.

This catches compiler bugs near their origin.

---

# 27. Performance Engineering Policy

Do not optimize the compiler blindly.

Measure separately:

## Compiler Performance

- cold compile time,
- incremental compile time later,
- compiler peak RAM,
- frontend time,
- type-check time,
- backend time,
- linker time.

## Generated Program Performance

- execution time,
- memory consumption,
- binary size,
- startup latency.

The language may eventually optimize for both, but they are different problems.

---

# 28. “Zero-Cost” Policy

The project may use the term **zero-cost abstraction** only in this sense:

> A high-level abstraction should not impose costs beyond what an equivalent careful low-level implementation fundamentally requires, except for explicitly documented safety checks.

Do not claim that abstractions literally cost zero CPU cycles.

---

# 29. Bounds Checking

Safe indexing should be bounds checked unless statically proven safe.

Example:

```text
x = arr[i]
```

Compiler optimization may remove the check.

Unsafe unchecked indexing may be exposed separately.

The safety model must not silently become build-mode dependent.

---

# 30. Integer Overflow

This must be decided early.

Possible policy:

- checked arithmetic in debug and defined wrapping in release is easy but semantically mode-dependent,
- always wrapping is predictable but can hide bugs,
- always checked may cost performance where elimination fails,
- explicit wrapping/saturating operations can complement a default.

The project must choose a precise model before v0.1 exit.

Do not inherit a rule accidentally from C code generation.

---

# 31. Evaluation Order

Specify evaluation order explicitly.

Do not leave expressions dependent on C’s historical unspecified-order behavior.

The C backend must emit temporary variables where necessary to preserve language semantics.

---

# 32. Data Layout

Before exposing stable layout guarantees, distinguish:

```text
default language layout
C-compatible layout
packed layout
explicit alignment
```

Only promise what is needed.

FFI requires a C-compatible representation mechanism.

---

# 33. Strings and Unicode

Bootstrap principle:

> Keep compiler string semantics simple and exact.

Recommended distinction:

- bytes,
- UTF-8 string slice,
- owned UTF-8 string.

Indexing a UTF-8 string by integer should not pretend characters are fixed-width.

Possible bootstrap approach:

- byte operations are explicit,
- iteration over Unicode scalar values can come later,
- grapheme-cluster operations belong in higher-level libraries.

---

# 34. Collections

Do not make collections magical language syntax unless strong evidence justifies it.

`Vec[T]`, `HashMap[K,V]`, and related structures should preferably live in libraries.

Compiler magic should be reserved for semantics that libraries cannot express cleanly.

---

# 35. Allocator Strategy

The compiler itself will benefit from arenas.

Recommended architecture:

```text
Global/System Allocator
        │
        ├─ generic heap containers
        │
        └─ compiler arenas
```

Compiler AST/HIR/MIR allocations may use region/arena allocation for simplicity and speed.

Do not let compiler-internal arena design dictate the language’s public memory model.

---

# 36. Build System Before Package Manager

When ecosystem work begins:

1. design build graph,
2. define targets,
3. define compiler invocation,
4. define reproducible dependency identity,
5. only then build registry behavior.

A package registry is distribution infrastructure, not the foundation of compilation semantics.

---

# 37. Feature Admission Checklist

Before implementing any new language feature, answer all of these.

## Motivation

- What real program becomes meaningfully easier?
- Is the feature needed for self-hosting?
- Is there a library solution?

## Semantics

- What exactly does it mean?
- What are edge cases?
- Is behavior deterministic?

## Type System

- How does it interact with inference?
- Generics?
- References?
- ownership?

## Runtime

- Does it allocate?
- Does it require metadata?
- Does it require a runtime service?

## Performance

- Is cost visible?
- Can compiler optimize it?

## FFI

- Does it cross ABI boundaries?

## Tooling

- Can parser/formatter/LSP understand it cleanly?

## Bootstrap

- Can Stage-0 implement it without disproportionate complexity?

## Compatibility

- Can it be extended later without breaking syntax?

If these questions do not have reasonable answers, the feature is not ready.

---

# 38. RFC Process

After the initial constitution, non-trivial changes should use small RFCs.

Recommended template:

```text
# RFC: Feature Name

## Summary
## Motivation
## User-facing syntax
## Detailed semantics
## Type-system interaction
## Ownership interaction
## Runtime cost
## Compiler architecture
## Alternatives
## Drawbacks
## Future compatibility
## Test plan
## Migration impact
```

An RFC may be rejected even if the feature is useful.

---

# 39. Definition of Done for a Language Feature

A feature is not done when the parser accepts it.

Done means:

- grammar specified,
- semantics documented,
- parser implemented,
- AST/HIR representation implemented,
- type checking implemented,
- lowering implemented,
- backend implemented,
- positive tests,
- negative tests,
- diagnostic tests,
- interaction tests with relevant existing features,
- at least one non-trivial example,
- no known bootstrap blocker introduced.

---

# 40. Definition of Done for a Compiler Phase

A phase is complete only when:

1. all required language features exist,
2. all compiler layers support them,
3. test suite is green,
4. diagnostics are usable,
5. no known correctness bug undermines phase guarantees,
6. next phase does not require bypassing current abstractions,
7. documentation reflects actual behavior.

---

# 41. Repository Strategy

During Stage-0:

```text
project/
├── compiler-stage0/
│   └── Rust implementation
├── compiler/
│   └── future self-hosted implementation
├── std/
├── tests/
│   ├── pass/
│   ├── fail/
│   ├── run/
│   └── bootstrap/
├── examples/
├── docs/
│   ├── language/
│   ├── compiler/
│   └── rfcs/
└── scripts/
```

After self-hosting:

```text
compiler-stage0/
```

becomes mostly frozen bootstrap infrastructure.

Do not delete it.

---

# 42. Versioning Strategy

Before v1.0, breaking changes are allowed.

But they should still be intentional.

Suggested version meaning:

```text
0.MINOR.PATCH
```

- MINOR: meaningful language/compiler milestone,
- PATCH: bugfixes and compatible implementation improvements.

Do not assign every tiny internal change a public language version.

---

# 43. Bootstrap Seed Preservation

The Stage-0 compiler should eventually become:

- small,
- frozen,
- auditable,
- reproducible enough to rebuild on supported systems.

Avoid continuously adding modern language features to Stage-0 after self-hosting.

Its future role is trust bootstrapping.

---

# 44. Security and Trust Considerations

Self-hosting introduces compiler trust concerns.

Eventually consider:

- deterministic builds,
- diverse double compilation,
- source-based bootstrap chains,
- signed releases,
- compiler provenance.

These are not v0.5 blockers, but the architecture should not prevent them.

---

# 45. Major Risk Register

## Risk 1 — Feature Explosion

Symptom:

> New features arrive faster than semantic foundations stabilize.

Mitigation:

- phase gates,
- self-host freeze,
- RFC discipline.

---

## Risk 2 — Stage-0 Becomes Permanent

Symptom:

> Rust implementation becomes so advanced that rewriting feels impossible.

Mitigation:

- intentionally constrained Stage-0,
- begin self-hosted experiments in v0.2,
- feature freeze at v0.4.

---

## Risk 3 — C Backend Leaks Into Language Semantics

Symptom:

> Language behavior follows C because C codegen was easier.

Mitigation:

- define semantics independently,
- use temporaries and helper runtime code where necessary,
- keep IR as semantic source of truth.

---

## Risk 4 — Borrow Checker Blocks Progress

Symptom:

> Attempt to solve the complete lifetime problem before self-hosting.

Mitigation:

- conservative lexical/limited borrow model first,
- reject complex safe programs,
- expand later.

---

## Risk 5 — Syntax Churn

Symptom:

> Every milestone redesigns existing syntax.

Mitigation:

- constitution,
- syntax rules,
- postpone uncertain syntax-heavy systems such as macros/traits.

---

## Risk 6 — Standard Library Explosion

Symptom:

> More time is spent building libraries than the compiler.

Mitigation:

- compiler-oriented minimal std,
- layered std architecture.

---

## Risk 7 — Premature Native Backend

Symptom:

> Months spent on instruction selection/register allocation before self-hosting.

Mitigation:

- C backend first,
- native backend after v0.5.

---

## Risk 8 — “Fast” Becomes Benchmark Theater

Symptom:

> Microbenchmark scores drive unsafe or inconsistent language choices.

Mitigation:

- performance suites,
- semantic correctness first,
- compare generated code,
- profile real workloads.

---

# 46. What Must Not Be Coupled

Keep these concerns separate.

## Syntax ≠ Semantics

Surface syntax may evolve while internal semantics remain stable.

## Language ≠ Standard Library

Not every convenient operation needs compiler support.

## Language ≠ Build System

Compilation semantics should not depend on a particular registry.

## MIR ≠ Backend

Do not encode C-specific behavior into MIR.

## Unsafe ≠ Untyped

Unsafe does not disable the type system.

## Self-Hosting ≠ Production Readiness

A self-hosted language may still be immature.

---

# 47. Senior Engineer Review Gates

A senior reviewer should explicitly approve the following gates.

## Gate A — v0.0 Architecture

Approve:

- spans,
- parser architecture,
- AST ownership model,
- diagnostic representation.

## Gate B — v0.1 Semantics

Approve:

- numeric semantics,
- evaluation order,
- local scope model,
- MIR fundamentals.

## Gate C — v0.2 Data Model

Approve:

- struct/enum layout approach,
- slices,
- match lowering.

## Gate D — v0.3 Safety Model

Approve:

- ownership,
- moves,
- references,
- raw pointers,
- unsafe boundary,
- FFI.

## Gate E — v0.4 Bootstrap Completeness

Ask:

> Can the compiler be written now?

If yes, freeze features.

## Gate F — v0.5 Self-Hosting Verification

Approve:

- Stage-1 → Stage-2,
- Stage-2 → Stage-3,
- test equivalence,
- clean rebuild.

## Gate G — Post-Self-Host Architecture

Only now approve work on:

- native backend,
- advanced traits,
- async,
- metaprogramming.

---

# 48. Suggested Development Cadence

Each implementation cycle should be:

```text
1. Specify semantics
2. Add parser support
3. Add AST/HIR representation
4. Add type checking
5. Add MIR lowering
6. Add backend support
7. Add positive tests
8. Add negative tests
9. Add diagnostic tests
10. Add real example
11. Benchmark if performance-relevant
12. Update docs
```

Do not implement syntax first and “figure out semantics later.”

---

# 49. Example Bootstrap Feature Dependency Order

Recommended strict order:

```text
tokens
  ↓
expressions
  ↓
variables
  ↓
functions
  ↓
control flow
  ↓
structs
  ↓
enums
  ↓
arrays
  ↓
slices
  ↓
match
  ↓
modules
  ↓
references
  ↓
raw pointers
  ↓
ownership/moves
  ↓
unsafe
  ↓
allocation
  ↓
FFI
  ↓
file I/O
  ↓
generics
  ↓
Option / Result
  ↓
collections
  ↓
SELF-HOST
```

Some implementation work can overlap, but semantic dependencies should remain clear.

---

# 50. Minimal Self-Hosting Language Surface

The project should attempt self-hosting once the language supports this complete set:

```text
Primitive numeric types
bool

let
mut

functions
return

if / else
while
for
break
continue

struct
enum
payload enums
match

fixed arrays
slices
strings

modules
imports

&T
&mut T
*T
unsafe

move semantics
basic deterministic destruction

heap allocation abstraction

C FFI

generics

Option[T]
Result[T,E]
? propagation

Vec[T]
String
HashMap[K,V] or equivalent compiler map

basic filesystem I/O
```

Anything else requires justification.

---

# 51. Example Target Syntax Snapshot

This is a direction, not a frozen grammar.

```text
module compiler.parser

import compiler.ast
import compiler.lexer
import std.collections.Vec

enum ParseError {
    UnexpectedToken(Token)
    EndOfFile
}

struct Parser {
    tokens: Vec[Token]
    index: usize
}

impl Parser {
    fn parse_expr(&mut self) -> Result[Expr, ParseError] {
        let token = self.peek()?

        match token.kind {
            Number => {
                let value = self.parse_number()?
                Ok(Expr.Int(value))
            }

            Identifier => {
                let name = self.parse_identifier()?
                Ok(Expr.Name(name))
            }

            _ => Err(ParseError.UnexpectedToken(token))
        }
    }
}
```

Note:

`impl` may or may not exist before self-hosting.

If method syntax complicates the bootstrap, equivalent free functions are acceptable:

```text
fn parser_parse_expr(parser: &mut Parser) -> Result[Expr, ParseError]
```

Self-hosting takes precedence over cosmetic elegance.

---

# 52. Questions That Must Be Answered Before Implementation

These are mandatory design questions.

## Before v0.1

- What is the integer overflow policy?
- What is evaluation order?
- Are numeric casts explicit?
- Is shadowing legal?
- Are blocks expressions?
- Is semicolon behavior significant?
- What is the entry point?
- What is Boolean syntax?
- Are implicit returns allowed?

## Before v0.2

- How are enums represented?
- What patterns exist?
- Are matches exhaustive?
- What exactly is a slice?
- How are strings represented?
- Are arrays value types?

## Before v0.3

- Exact move semantics?
- What types are Copy?
- Exact mutable aliasing rule?
- What does unsafe permit?
- How does deterministic destruction work?
- What is FFI layout syntax?
- How do modules map to files?

## Before v0.4

- How are generics instantiated?
- Are generic implementations compiled lazily?
- How are generic errors diagnosed?
- Is `Result` language-known or library-defined?
- What exactly does `?` lower to?
- What minimum collections are required?

## Before v0.5

- Is every compiler subsystem expressible?
- Are diagnostics sufficient to debug the compiler written in the language?
- Is the self-hosted compiler memory usage acceptable?
- Is Stage-0 behavior frozen enough for differential testing?

---

# 53. Questions Explicitly Deferred Until After Self-Hosting

Do not block v0.5 on these.

- Full lifetime syntax?
- Trait object representation?
- Specialization?
- async syntax?
- generators?
- procedural macros?
- reflection?
- comptime?
- hygienic macros?
- exceptions?
- GC integration?
- GPU kernels?
- operator overloading?
- custom literal suffixes?
- variadic generics?
- dependent types?

---

# 54. Post-Self-Hosting Innovation Areas

Once the project is self-hosted and stable, it can deliberately push boundaries.

Potential high-value directions:

## Compile-Time Execution

```text
const table = comptime {
    generate_table(1024)
}
```

Goals:

- replace many macro use cases,
- generate static data,
- perform validation,
- enable efficient specialization.

## Explicit Allocation Effects

Possible future design where APIs expose allocation behavior more clearly.

## Region/Arena Inference

Explore compiler-assisted regional allocation without mandatory GC.

## High-Level SIMD

Allow generic algorithms to vectorize without architecture-specific code.

## GPU Execution

Potential unified language subsets for CPU/GPU.

## Safer FFI

Generate bindings with layout and ownership contracts.

## Advanced Static Analysis

- escape analysis,
- alias analysis,
- effect analysis,
- dataflow-based borrow checking.

These belong after the foundation is proven.

---

# 55. Project Success Metrics

Do not judge success only by feature count.

Track:

## Bootstrap

- Can compiler build itself?
- How many bootstrap stages?
- Is Stage-0 required day-to-day?

## Correctness

- compiler crash rate,
- conformance failures,
- miscompilation count.

## Compiler Performance

- clean build time,
- compiler RAM.

## Generated Code

- runtime performance,
- memory,
- binary size.

## Language Quality

- lines of compiler source,
- workaround patterns,
- frequency of unsafe in self-hosted compiler,
- error-message quality.

## Ecosystem Readiness

Later:

- supported targets,
- tooling reliability,
- package build reproducibility.

---

# 56. First Concrete Implementation Sequence

A senior engineer starting tomorrow should execute in this order.

## Step 1 — Freeze the Project Constitution

Create:

```text
docs/language/constitution.md
```

Resolve every unanswered v0.1 semantic question.

Do not write significant code before this is sufficiently clear.

## Step 2 — Create the Compiler Workspace

Set up:

```text
compiler-stage0/
tests/
examples/
docs/
scripts/
```

CI must run immediately.

## Step 3 — Implement SourceManager + Span

Before the lexer.

Every token and syntax node must be able to point to source.

## Step 4 — Implement Lexer

Add exhaustive unit tests.

## Step 5 — Implement Parser

Start with:

```text
fn declarations
blocks
let
expressions
if
while
return
```

## Step 6 — Implement AST Dump

This makes parser debugging cheap.

## Step 7 — Implement Name Resolution

Use internal IDs.

Do not let later phases repeatedly look up raw strings.

## Step 8 — Implement v0.1 Type Checker

Keep type rules explicit.

## Step 9 — Introduce HIR

Normalize syntax before backend work grows.

## Step 10 — Introduce Minimal MIR

Even if initially small.

Do not generate C directly from AST.

## Step 11 — Implement C Backend

Generate readable C first.

Correctness before elegance.

## Step 12 — Compile Real Programs

Use the mandatory v0.1 example suite.

## Step 13 — Freeze v0.1

Only after semantic edge cases are tested.

## Step 14 — Add v0.2 Data Types

Structs → enums → arrays → slices → match.

## Step 15 — Write a Lexer in the New Language

This is the first serious bootstrap proof.

## Step 16 — Write a Parser Experiment in the New Language

Identify missing abstractions.

## Step 17 — Implement v0.3 Systems Features

References, pointers, ownership, modules, FFI, allocation, files.

## Step 18 — Start `compiler/` Self-Hosted Tree

Do not wait for v0.4 to create it.

## Step 19 — Add v0.4 Generics and Error Types

Only what the compiler needs.

## Step 20 — Freeze Features

No unrelated language work.

## Step 21 — Complete Self-Hosted Compiler

Port subsystem by subsystem.

## Step 22 — Bootstrap Stage-1, Stage-2, Stage-3

Run differential and conformance testing.

## Step 23 — Declare Self-Hosting

Rust Stage-0 becomes bootstrap seed.

## Step 24 — Stabilize

Profile and clean up before post-self-host features.

---

# 57. Phase Review Template

At the end of every phase, create a file like:

```text
docs/reviews/v0.2-review.md
```

Template:

```text
# v0.X Phase Review

## Intended Goals

## Completed Features

## Compiler Architecture Changes

## Semantic Decisions Frozen

## Known Limitations

## Deferred Work

## Test Coverage

## Performance Notes

## Bootstrap Progress

## Risks Introduced

## Required Work Before Next Phase

## Go / No-Go Decision
```

This prevents project memory from disappearing into commit history.

---

# 58. Decision Log

Maintain:

```text
docs/decisions/
```

Examples:

```text
0001-c-backend-for-bootstrap.md
0002-no-mandatory-gc.md
0003-ownership-model.md
0004-result-errors.md
```

Each decision should include:

- context,
- decision,
- alternatives,
- consequences,
- revisit conditions.

---

# 59. Technical Debt Policy

Technical debt is acceptable when:

- isolated,
- documented,
- does not change language semantics,
- has an explicit removal milestone.

Technical debt is unacceptable when it silently becomes:

- ABI,
- syntax,
- ownership semantics,
- module semantics,
- type-system behavior.

Prototype implementation debt is cheap.

Accidental semantic debt is extremely expensive.

---

# 60. Final Strategic Principle

When uncertain between:

```text
A) a more powerful feature now
B) a smaller language that can self-host sooner
```

prefer **B**, unless A prevents a known architectural dead-end.

Once self-hosting is achieved, the project gains a radically better development loop:

```text
design language feature
        ↓
implement compiler feature
        ↓
compiler itself immediately uses language
        ↓
weaknesses become visible
        ↓
refine language
```

The compiler becomes the language’s first major real-world application.

That feedback loop is more valuable than trying to predict the complete perfect language in advance.

---

# 61. One-Page Project Memory

If only one section can be remembered, remember this:

```text
GOAL
----
Self-host early.
Keep performance ceiling near systems languages.
Keep syntax readable.
Keep costs explicit.
Keep runtime optional.

BOOTSTRAP
---------
Rust Stage-0
    ↓
C backend
    ↓
native
    ↓
language gains compiler-complete subset
    ↓
compiler rewritten in language
    ↓
Stage-1
    ↓
Stage-2
    ↓
Stage-3
    ↓
self-host

BEFORE SELF-HOST
----------------
primitives
functions
control flow
struct
enum
match
arrays
slices
strings
modules
references
pointers
ownership
unsafe
allocation
FFI
generics
Option
Result
collections
file I/O

DO NOT PRIORITIZE BEFORE SELF-HOST
---------------------------------
async
macros
reflection
JIT
GC
custom linker
custom assembler
advanced optimizer
GPU
complex traits
package registry
advanced lifetime syntax

COMPILER PIPELINE
-----------------
Source
↓
Lexer
↓
Parser
↓
AST
↓
Resolve
↓
HIR
↓
Type Check
↓
Typed HIR
↓
MIR
↓
Backend

RULE
----
Every feature must earn its complexity.
Every semantic decision must be explicit.
Every phase must have entry and exit criteria.
Do not let the bootstrap backend define the language.
Do not let feature excitement delay self-hosting.
```

---

# 62. Recommended Next Document

The next project document should be:

```text
LANGUAGE_CONSTITUTION_v0.1.md
```

It should convert the open questions in this master plan into exact semantic decisions.

Minimum topics:

1. lexical grammar,
2. identifier rules,
3. primitive types,
4. literals,
5. numeric conversions,
6. overflow,
7. evaluation order,
8. bindings,
9. mutability,
10. scope,
11. functions,
12. return semantics,
13. blocks,
14. if,
15. loops,
16. arrays,
17. structs,
18. enums,
19. pattern matching,
20. strings,
21. ownership,
22. borrowing,
23. unsafe,
24. errors,
25. modules,
26. generics,
27. FFI,
28. layout,
29. entry point,
30. standard library boundary.

Only after those decisions are sufficiently precise should implementation begin in earnest.

---

## End State

The project should eventually reach this state:

```text
A small auditable bootstrap compiler exists.
            │
            ▼
The production compiler is written in the language itself.
            │
            ▼
The language can target native, freestanding and WASM environments.
            │
            ▼
High-level abstractions compile to predictable low-level behavior.
            │
            ▼
Unsafe power exists, but safe code remains the normal path.
            │
            ▼
The syntax remains compact and readable despite increasing capability.
```

That is the architectural destination.

The immediate destination is much smaller:

> **Build the smallest correct language that can build itself, then let the self-hosted compiler drive the language’s evolution.**
