# 🧪 ᚱuneWay

*RuneWay* is a programming language written in Rust, with syntax inspired by Rust, Python, and JavaScript.

> RuneWay is under active development. The `runec` CLI can compile the currently supported
> language subset to a native executable or execute it through the Cranelift JIT.

## 🔧 Features (WIP)

### ✨ Language Features

- [x] Comments (`//`, `/* */`)
- [x] Function declarations and calls (`act name() {}`)
- [x] Local bindings (`let`, `let mut`)
- [x] Primitive literals (`int`, `float`, `bool`, `char`, `string`)
- [x] Static type annotations in functions (`act f(x: int) -> int`)
- [x] Tuple and array type annotations
- [x] Integer arithmetic (`+`, `-`, `*`, `/`, `%`)
- [x] Integer bitwise operations (`&`, `|`, `^`, `<<`, `>>`)
- [x] Integer comparisons (`==`, `!=`, `<`, `<=`, `>`, `>=`)
- [x] Conditional expressions (`if`, `else if`, `else`)
- [ ] Remaining binary and unary operations
- [ ] String Interpolation (`f"..."`, `r"..."`, `fr"..."`)
- [ ] Loops (`while`, `for`, `loop`)
- [ ] Constants (`const PI: float = 3.14`)
- [ ] Generic types (`SomeType<T, E, 3>`)
- [ ] Assignments and destructuring lowering
- [ ] `null` and nullable types

### 🧱 Architecture

RuneWay is a compiled language. The pipeline is:

```
source (.rnw)
   │
   ▼
 Lexer ──► Tokens
   │
   ▼
 Parser (Recursive Descent + Pratt) ──► AST
   │
   ▼
 HIR lowering ──► unresolved HIR
   │
   ▼
 Name resolution ──► resolved HIR
   │
   ▼
 Semantic type checking ──► TypeInfo
   │
   ▼
 MIR lowering ──► MIR
   │
   ▼
 Cranelift IR codegen ──► JIT execution / object file
```

- [x] Lexer (out: Tokens)
- [ ] Parser (out: AST, Recursive Descent + Pratt) — *in progress*
- [ ] HIR (out: HIR) — *in progress*
- [x] Basic name resolution for functions, parameters, locals, primitive types, and built-ins
- [x] Basic semantic type checking for calls, arguments, locals, and function returns
- [x] Built-in declarations separated from the runtime ABI
- [x] Runtime ABI declarations and native `print`/`println` symbols
- [x] Basic MIR lowering for functions, locals, literals, calls, and returns
- [x] Cranelift code generation with shared JIT and AOT lowering
- [x] Basic `runec` CLI pipeline with binary output and JIT execution

### Current Compiler Scope

The implemented path for the currently supported subset is:

```text
AST
 └─► HIR lowering
      └─► name resolution
           └─► type checking
                └─► TypeInfo
                     └─► MIR lowering
                          └─► Cranelift JIT / object emission
```

HIR currently represents functions, parameters, local bindings, literals, blocks, paths, calls,
conditional expressions, tuple types, and array types. Resolved value paths use a common `Res`
representation for locals, definitions, and compiler-provided built-ins.

Semantic analysis currently provides:

- duplicate and unresolved name diagnostics through the shared diagnostic system;
- primitive, struct, and enum type resolution;
- local and function signature type information;
- argument count and type checks;
- function return type checks;
- built-in contract constraints such as `Display`.

MIR and codegen support the subset represented by HIR: functions, locals, primitive literals,
blocks, conditional branches, user and runtime calls, and returns. JIT and AOT share the same
Cranelift IR generation. The stages are connected by `runec` into source-to-binary and
source-to-JIT pipelines.

### Compiler Crates

- `runec_ast` — syntax tree definitions.
- `runec_parse` — lexer and parser.
- `runec_source` — source files, positions, spans, and source maps.
- `runec_errors` — shared diagnostics and rendering.
- `runec_hir` — HIR definitions and AST-to-HIR lowering.
- `runec_semantic` — name resolution and type checking.
- `runec_mir` — MIR definitions and HIR-to-MIR lowering.
- `runec_codegen_cranelift` — shared Cranelift lowering with JIT and AOT backends.
- `runec_builtins` — language-visible built-in declarations and constraints.
- `runec_abi` — stable runtime function IDs and ABI signatures.
- `runec_runtime` — native implementations and runtime symbol resolution.
- `runec_utils` — shared compiler utilities and macros.
- `runec_test_utils` — source fixtures shared by compiler tests.
- `runec_proc_macro_utils` — procedural macros used by compiler crates.
- `runec` — compiler CLI entry point and pipeline driver.

### 🪵 Built-ins

- [x] Language declarations for `print` and `println`
- [x] `Display` constraint implemented for `str`
- [x] Native runtime symbols for string output
- [x] MIR/ABI lowering from RuneWay `str` to `(ptr, len)`
- [ ] `Display` implementations for numeric and user-defined types
- [ ] Native console in (`input`)

### 🧩 Standard Library

- [ ] Module System (Imports: `import some_module::some_submodule`)
- [ ] std::buffered
- [ ] std::http
- [ ] std::json
- [ ] std::itertools
- [ ] std::random
- [ ] std::decimal
- [ ] std::math
- [ ] std::files
- [ ] std::time
- [ ] std::mem

### 🔩 OOP (or not exactly)

- [ ] Method calls (`a.iter()`)
- [ ] User-defined structs
- [ ] User-defined contracts and implementations

### 📢 Errors

- [x] Error reporter (Rust like)
- [x] Shared diagnostics for lowering, name resolution, type checking, MIR, and codegen
- [ ] User-defined Error Throwing

## Installation

Build and test the workspace:

```shell
cargo build --workspace
cargo test --workspace
```

Compile or JIT-run the example program:

```shell
cargo run -p runec -- example/hello_world.rnw -o hello
cargo run -p runec -- example/hello_world.rnw --jit
```

## 📖 Documentation

The codebase and this README currently serve as the primary project documentation.

- [`runec` command-line interface](docs/cli.md) — compiler CLI and compilation-unit model.
- [Example programs](docs/examples.md) — supported syntax demonstrated by repository fixtures.
- [Frontend pipeline](docs/frontend-pipeline.md) — compiler stages from tokens to type checking.
- [Testing](docs/testing.md) — workspace checks and test organization guidelines.
- [Style guide](STYLE_GUIDE.md) — project conventions for compiler code and documentation.

<!--Temporary removed

## 🤝 Contributing

We welcome your issues about bugs, ideas, or suggestions.
-->

## 📬 Contact me

- Telegram: [@voiris](https://t.me/voiris)
- Telegram Channel: [Потёмки Войриса](https://t.me/voiris_shadow)
- Github: [github.com/Voiris](https://github.com/Voiris)
- Carrd: [Voiris](https://voiris.carrd.co/)

## 📄 License

MIT License. See [LICENSE](LICENSE) for details.
