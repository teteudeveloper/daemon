# Development

Install the packages listed in the [README](../README.md#install), then:

```sh
./scripts/download-models.sh
ollama pull qwen3:4b-instruct
```

## Checks

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-features
```

Two groups of tests need a real session and only run on request. The first one plays silence.

```sh
cargo test -p daemon-audio -- --ignored
cargo test -p daemon-system -- --ignored
```

On machines with little memory, set `CARGO_BUILD_JOBS=4`. Whisper takes a lot of it to compile.

## Trying things without the service

The `dev-text` feature adds commands that are not part of the product:

```sh
cargo run -p daemond --features dev-text -- say "São 14:30."
cargo run -p daemond --features dev-text -- voice-test --voice F2
cargo run -p daemond --features dev-text -- try "que horas são"
cargo run -p daemond --features dev-text -- hear speech.wav
cargo run -p daemond --features dev-text -- wake-test
```

`try` executes safe requests for real and only describes the ones that need a confirmation. `hear` takes WAV files at 16 kHz. `wake-test` uses the microphone and records nothing.

## Measuring the language model

```sh
cargo run --release -p daemond --features dev-text -- evaluate evals/requests.toml
```

It asks the configured model each request in [evals/requests.toml](../evals/requests.toml), with the default settings and a temporary home. Actions are simulated, while questions about the computer and the web are real, so it needs Ollama and a connection. Add `--config FILE` to measure other settings. Run it before and after changing the prompt, the tools or the model. Answers vary a little between runs.

Each case lists the tools it must use (`calls`), text their arguments must contain (`arguments`), whether it must ask for a confirmation (`confirms`), words of which one must be said (`says`) and words that must not be said (`avoids`).

## The web page

This serves the page with a fake assistant:

```sh
cargo run -p daemon-web --example preview -- /tmp/daemon-preview
```

## The Vulkan shader compiler

`tools/vulkan/bin/glslc` works around a bug in the whisper.cpp bundled with `whisper-rs-sys` 0.15.0: some shaders declare the same rounding mode twice, which recent versions of `glslc` reject. `.cargo/config.toml` puts it ahead of the system compiler. Remove both when the library is fixed.

## Conventions

- Commits follow [Conventional Commits](https://www.conventionalcommits.org), in English, in one short line without a scope.
- Identifiers are in English. What the user reads or hears is in Portuguese.
- Code carries no comments. Names should be enough, and reasons belong in the [decision records](adr/README.md).
- `unwrap`, `expect`, `todo!` and unsafe code are denied outside tests.
