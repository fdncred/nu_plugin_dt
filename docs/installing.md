# Installing

## Requirements

- Rust 1.97.1 or newer, the `rust-version` in `Cargo.toml`.
- A checkout of [Nushell](https://github.com/nushell/nushell) on its main branch, in a directory
  named `nushell` next to this repository.
- A `nu` built from that checkout.

The Nushell checkout is needed because of how dates cross the plugin boundary. Nushell's main
branch backs its `date` values with Jiff, and so does dt. The Nushell crates on crates.io still
use chrono. `Cargo.toml` points every Nushell crate at the sibling checkout:

```toml
[patch.crates-io]
nu-path = { path = "../nushell/crates/nu-path" }
nu-plugin = { path = "../nushell/crates/nu-plugin" }
nu-plugin-test-support = { path = "../nushell/crates/nu-plugin-test-support" }
nu-protocol = { path = "../nushell/crates/nu-protocol" }
nu-utils = { path = "../nushell/crates/nu-utils" }
```

Build `nu` and dt from the same checkout. A `nu` from another version may refuse to load the
plugin, or disagree with it about what a date is. This stays a requirement until a Nushell
release ships Jiff-based dates.

The checkout's version has to satisfy the Nushell requirements in `Cargo.toml`, currently
`0.117.0`, which means any 0.117.x. Cargo ignores a `[patch]` entry whose version doesn't match,
prints a warning that the patch was not used, and builds against the chrono-based crates from
crates.io instead. When Nushell's main branch moves to a new minor version, bump those
requirements to match.

## Build and install

The two repositories sit side by side:

```text
src/
├── nushell/
└── nu_plugin_dt/
```

```nushell
> git clone https://github.com/nushell/nushell
> git clone https://github.com/fdncred/nu_plugin_dt
> cd nushell
> cargo install --path .
> cd ../nu_plugin_dt
> cargo install --path .
```

`cargo install` puts both `nu` and `nu_plugin_dt` in `~/.cargo/bin`.

## Register the plugin

Start the `nu` you built and add the plugin to its registry:

```nushell
> plugin add ~/.cargo/bin/nu_plugin_dt
> plugin use dt
```

On Windows the binary is `nu_plugin_dt.exe`. Run `dt` to check that it loaded; it prints every
`dt` command.

After you rebuild dt, run `plugin add` again so the registry gets any changed command
signatures, then start a new `nu`.

## The locale feature

The `locale` feature is on by default. It renders the strftime directives `%c`, `%x`, `%X` and
`%r` with ICU4X in the locale Nushell's `format date` uses: `$env.LC_ALL`, then `$env.LC_TIME`,
then `$env.LANG`, then the system locale.

To build without ICU4X:

```nushell
> cargo install --path . --no-default-features
```

Those four directives then use Jiff's POSIX-style rendering whatever the locale. Everything else
works the same.

## Running the tests

```nushell
> cargo test
```

`tests/examples.rs` runs the examples of every command's `help` with `$env.TZ` set to
`America/New_York` and compares each result with the one shown in the help. It also fails for
any command with fewer than two examples. The examples in these docs use the same time zone.

The recurrence engine behind `dt seq` has snapshot tests, written with
[insta](https://insta.rs/), in `src/recurrence/snapshots`.
