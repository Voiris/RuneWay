# Testing

Run the full workspace test suite before changing shared compiler crates:

```shell
cargo test --workspace
```

For frontend work, keep lexer, parser, lowering, resolution, and type-checking tests close to the
crate that owns the behavior. This keeps failures local and makes regressions easier to diagnose.

Conditional execution fixtures live in `compiler/runec/tests/fixtures/conditionals/`.
Give each `.rnw` source a matching `.stdout` file containing the expected output.
The CLI test discovers the fixtures automatically and checks each against both JIT
execution and the generated native executable.

```shell
cargo test -p runec --test cli conditional_fixtures_match_in_jit_and_aot -- --exact
```
