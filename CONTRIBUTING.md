# Contributing

Before opening a pull request, run:

```
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

Window calculations live in `src/geometry.rs` and have unit tests. Everything that talks to Windows is
in `src/main.rs`; please try those changes with Stremio open and say what you tested.

Please don't include copyrighted video frames in screenshots.
