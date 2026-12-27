# Contributing

Thank you for your interest in Daemon.

## Before you start

- For bugs, open an issue with the steps, the distribution, the desktop and the relevant logs. Logs never include what you said, but review them before posting.
- For new features, open an issue first, so that the design can be discussed.
- Vulnerabilities go through [SECURITY.md](SECURITY.md), never through a public issue.

## Workflow

1. Fork the repository and create a branch.
2. Follow the setup and the conventions in [docs/development.md](docs/development.md).
3. Add tests for what you change.
4. Run the checks:

   ```sh
   cargo fmt --all --check
   cargo clippy --workspace --all-targets --all-features -- -D warnings
   cargo test --workspace --all-features
   ```

5. Open a pull request that explains what changed and how you tested it.

## Rules that are not negotiable

- Audio, transcripts and memories never leave the computer, except for devices paired by the user.
- The language model never confirms an action.
- New tools assess their own risk, ask when in doubt and report only what they observed.
- Tests never touch the real system: use fakes for power, deletion, packages and audio.

## License

Unless you state otherwise, your contributions are licensed under MIT and Apache-2.0, without additional terms.
