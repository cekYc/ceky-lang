# Language Constitution through v0.1

Status: frozen and implemented through phase v0.1. Changes require a recorded decision and test migration.

This document fixes the bootstrap lexical surface and the scalar procedural semantics implemented in v0.1. Later language features remain unspecified.

The v0.0 boundary remains documented historically below. The rules under
“v0.1 semantic decisions” are now both the language specification and the
implemented Gate B contract.

## Source and lexical grammar

- Source files are UTF-8. Spans use byte offsets; source rendering is responsible for translating them to human-readable lines and columns.
- Space, tab, carriage return, and line feed are whitespace. A line break has no semantic meaning.
- Identifiers use the bootstrap grammar `[A-Za-z_][A-Za-z0-9_]*`. Unicode may appear in comments but is not accepted in identifiers during the bootstrap.
- Keywords are lowercase, case-sensitive, and recognized only after scanning a complete identifier. The v0.1 reserved words are `fn`, `let`, `mut`, `if`, `else`, `while`, `for`, `break`, `continue`, `return`, `true`, and `false`.
- `//` begins a line comment. `/*` begins a block comment and `*/` ends it. Block comments nest. Comments are whitespace and never enter the AST.
- The v0.0 lexer recognizes a double-quoted region as an opaque string token so it can locate an unterminated string. It does not decode the contents or grant strings language semantics; those decisions remain v0.2 work.
- An integer literal is one or more decimal digits, with `_` permitted only between digits. A floating literal adds a fractional part, an exponent, or both. The fraction requires digits on both sides of `.`, and an exponent is `e` or `E`, an optional sign, then digits. `_` remains permitted only between digits. A leading sign is a separate unary operator. Base prefixes, type suffixes, and special floating spellings are not part of v0.1.
- The bootstrap punctuation set is `(`, `)`, `{`, `}`, `,`, `:`, `;`, `->`, `+`, `-`, `*`, `/`, `%`, `==`, `!=`, `<`, `<=`, `>`, `>=`, `&&`, `||`, `!`, `=`, `+=`, `-=`, `*=`, and `/=`. A lexer always chooses the longest valid token. The words `for`, `break`, and `continue` remain reserved but are outside the authorized v0.1 surface and are rejected by the parser.
- An invalid character, malformed number, or unterminated block comment is a located lexical error. Lexing must still make progress.

## v0.0 grammar boundary

A source file is a sequence of function declarations. A function declaration has one canonical skeleton:

```text
fn name(parameter: Type, other: Type) -> ReturnType {
    body
}
```

Parameters and the `-> ReturnType` clause may be absent. Parameter and type names use identifiers; v0.1 resolution classifies the authorized primitive type names. A block is delimited by `{` and `}`. Declarations are parsed with recursive descent and expressions within a block use precedence-aware parsing. Acceptance at this historical v0.0 boundary establishes syntax only; v0.1 continues through separate semantic representations.

## v0.1 semantic decisions

### Numeric behavior

- Every integer type, including `isize` and `usize`, uses checked `+`, `-`, `*`, signed unary negation, and the corresponding compound assignments in every build mode. Overflow is a compile-time diagnostic when proven during compilation and otherwise traps before producing a value. Optimization mode never changes this behavior.
- Binary arithmetic requires two values of the same numeric type; `%` is integer-only. Unary `-` accepts signed integers and floats. There are no implicit numeric conversions and v0.1 has no cast syntax. Contextual literal typing is the sole exception described below.
- Wrapping and saturating arithmetic, when exposed, must be explicit. Neither operation is a v0.1 feature.
- Integer division truncates toward zero. Division or remainder by zero traps. Signed minimum divided or remaindered by `-1` traps as overflow, before C evaluates the operation. Otherwise, remainder has the dividend's sign and satisfies `a == (a / b) * b + (a % b)`.
- Numeric conversions are explicit. The only contextual exception is an unsuffixed literal: an integer literal may inhabit an integer type, and a floating literal may inhabit a floating type, if its value is representable. Without a constraining context, integer literals default to `i32` and floating literals default to `f64`.
- `f32` and `f64` use the host C implementation's IEC 60559/IEEE-754 binary formats, including division, NaN comparison behavior, infinities produced by arithmetic, and round-to-nearest operations. A finite literal that rounds to infinity is rejected. `isize` and `usize` use the native target's pointer width; Stage-0 v0.1 performs native compilation only.

### Evaluation and Boolean behavior

- Evaluation order is left to right for operands, function arguments, assignment targets, and assignment values. Assignment stores only after its target and value have both been evaluated.
- `&&` and `||` evaluate left to right and short-circuit. No other expression reorders or conditionally skips an operand unless its construct explicitly says so.
- Boolean literals are exactly `true` and `false`. Conditions require `bool`; integers, pointers, and other values have no truthiness conversion.
- `!` accepts only `bool`. Equality accepts two values of the same scalar type. Ordering accepts two values of the same numeric type. Function arguments are evaluated left to right and must exactly match the declared parameter types.

### Bindings and scope

- Every safe local is initialized by its `let` declaration. Reading uninitialized storage is not a safe-language operation.
- Bindings are immutable unless declared with `let mut`.
- Parameters are immutable in v0.1. Assignment targets are plain mutable local names; functions are callable only through a direct top-level function name and are not first-class values.
- Shadowing is legal only through a new `let`. The initializer is resolved before the new binding enters scope, so it may refer to an outer or earlier binding with the same name. The new binding is visible from the end of its declaration to the end of its lexical block.

### Blocks, semicolons, and returns

- Blocks are expressions. The final expression without a semicolon is the block value. An empty block or a block ending in a semicolon has no value and is valid only where no value is required in v0.1.
- A semicolon terminates an expression statement and suppresses that expression's value. Newlines never terminate statements. Declarations and `while` are grammar-delimited; an optional semicolon after `while` is accepted as a delimiter and has no semantic effect.
- A non-tail `if` or explicit block is grammar-delimited by its closing brace and does not require a semicolon when it has no value. A valued `if` or block in statement position requires `;` to explicitly discard that value. In expression position, `if` and blocks still produce their final expression value. Assignment expressions have no value; compound assignment reads the target once, evaluates its right operand second, performs checked arithmetic where applicable, and stores last.
- An `if` condition is `bool`. An `if` with `else` has the exact common branch type, with a branch that always returns compatible with the other branch. An `if` without `else` has no value and its continuing branch must have no value. A `while` condition is `bool`; its body and the loop itself have no value.
- A function whose body ends in a value expression returns that value implicitly. `return expression` exits immediately and remains valid. A value-returning function must return the declared type on every reachable path.
- Omitting `-> ReturnType` declares a no-value/unit-returning function. `return` without an expression is valid only in such a function.
- The executable entry point is exactly one top-level `fn main() -> i32` with no parameters. Its returned `i32` is the process exit status.
