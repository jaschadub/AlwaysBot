# rustpotter 3.0.2, as AlwaysBot builds it

This is rustpotter 3.0.2 from crates.io (Apache-2.0, by Miguel Álvarez Díez,
https://github.com/GiviMAD/rustpotter), used through `[patch.crates-io]` in
the workspace `Cargo.toml`. 3.0.2 is the last release.

## Why it is here

rustpotter 3 always depends on candle 0.2.2 for its neural network wake word
models. candle 0.2.2 depends on `zip` 0.6.6 and `memmap2` 0.7.1, which have
security advisories (RUSTSEC-2026-0367, -0368, -0369, -0429, -0545, -0548 and
RUSTSEC-2026-0186) and no fixed release in that line. It also only compiles
with `half` 2.4.

AlwaysBot only uses reference wake words (`WakewordRef`, built from the
user's own recordings and matched by comparing audio features). It never
loads or trains a neural network model, so candle is dead weight.

## What changed

- `Cargo.toml`: the published manifest was replaced by the original one
  (`Cargo.toml.orig` from the crate), and `candle-core` and `candle-nn` are
  optional, behind a new `nn` feature that is not on by default.
- `src/wakewords/mod.rs`, `src/lib.rs`: the `nn` module, `WakewordModel`,
  `WakewordModelTrain`, `ModelType`, `ModelWeights` and `TensorData` exist
  only with the `nn` feature.
- `src/detector.rs`: `add_wakeword_model` exists only with `nn`. Without it,
  loading a file that is not a reference wake word fails with the reference
  loader's error instead of trying the model loader.
- `.gitignore`, `logo.png` and the crates.io packaging files were dropped.

Nothing else was touched. Wake word files made before this change load the
same way, because they were always reference wake words.

## Dropping it

If a rustpotter release ever makes candle optional or moves to candle 0.9 or
newer (which use patched `zip` and `memmap2`), remove the `[patch.crates-io]`
entry and this folder.
