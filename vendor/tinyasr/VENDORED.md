# TinyASR, vendored

Source of [TinyASR](https://github.com/dkaraush/tinyasr) by Dmytro Karaush,
commit `82df8aaa266baacd80f54f80459028dd24e55b31` (2027-01-01), under the
Apache License 2.0 (`LICENSE`). `src/` is unchanged; `Cargo.toml` only lost
the lines for publishing and its release profile.

It is a copy, not a git dependency, because that repository holds every
model in its history and is a 2 GB download. The version on crates.io
(0.1.0) is from before the change to Apache 2.0 and must not be used.

Used only by `alwaysbot hearing-bench` in builds with the `tinyasr`
feature, which is off by default. To update it, copy `src/` and `LICENSE`
from a newer commit, check that the license still fits, and change the
commit above.
