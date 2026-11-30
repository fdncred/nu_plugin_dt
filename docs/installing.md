# Installing

## Requirements

- Rust 1.97.1 or newer, the `rust-version` in `Cargo.toml`. Only needed to build from source.
- A `nu` built from [Nushell](https://github.com/nushell/nushell)'s main branch, at version
  0.117.x.

The `nu` requirement comes from how dates cross the plugin boundary. Nushell's main branch backs
its `date` values with Jiff, and so does dt. Nushell 0.117.0 and the crates on crates.io still use
chrono. `Cargo.toml` points every Nushell crate at one commit on main:

```toml
[patch.crates-io]
nu-path = { git = "https://github.com/nushell/nushell", rev = "<commit>" }
nu-plugin = { git = "https://github.com/nushell/nushell", rev = "<commit>" }
...
```

Nushell refuses to load a plugin built for a different minor version, so a `nu` at 0.118 won't
load a dt built against 0.117.x. A chrono-based `nu` such as 0.117.0 loads it, but the two
disagree about what a date is. A `nu` built from the pinned commit always matches. To build one
from this repository's root:

```nushell
> let rev = open Cargo.toml | get patch.crates-io.nu-plugin.rev
> cargo install --locked --git https://github.com/nushell/nushell --rev $rev nu
```

This stays a requirement until a Nushell release ships Jiff-based dates.

The pinned commit's version has to satisfy the Nushell requirements in `Cargo.toml`, currently
`0.117.0`, which means any 0.117.x. Cargo ignores a `[patch]` entry whose version doesn't match,
prints a warning that the patch was not used, and builds against the chrono-based crates from
crates.io instead. When Nushell's main branch moves to a new minor version, bump those
requirements to match.

## Install a release

Each [release](https://github.com/fdncred/nu_plugin_dt/releases) has binaries for macOS, Linux
and Windows, on x86_64 and ARM64. [cargo-binstall](https://github.com/cargo-bins/cargo-binstall)
downloads the one for your system into `~/.cargo/bin`:

```nushell
> cargo binstall --git https://github.com/fdncred/nu_plugin_dt nu_plugin_dt
```

dt isn't on crates.io, because a published crate can't carry the `[patch.crates-io]` section and
would build against the chrono-based crates. `--git` has binstall read the package metadata from
the repository instead. On a system without a release binary, binstall builds from source, as
`cargo install --git https://github.com/fdncred/nu_plugin_dt` does.

## Build and install

```nushell
> git clone https://github.com/fdncred/nu_plugin_dt
> cd nu_plugin_dt
> cargo install --path .
```

Cargo fetches the Nushell crates from the pinned commit, so no Nushell checkout is needed.
`cargo install` puts `nu_plugin_dt` in `~/.cargo/bin`.

## Build against a local Nushell checkout

To try dt against changes in a Nushell checkout next to this repository, override the pinned
commit with a `.cargo/config.toml` in this repository. Git ignores that file, and Cargo prefers
its `[patch]` entries to the ones in `Cargo.toml`:

```toml
[patch.crates-io]
nu-path = { path = "../nushell/crates/nu-path" }
nu-plugin = { path = "../nushell/crates/nu-plugin" }
nu-plugin-test-support = { path = "../nushell/crates/nu-plugin-test-support" }
nu-protocol = { path = "../nushell/crates/nu-protocol" }
nu-utils = { path = "../nushell/crates/nu-utils" }
```

The paths are relative to this repository's root. While the file exists, Cargo rewrites the
Nushell entries in `Cargo.lock` to point at the checkout. Delete the file and run `cargo build`
before committing, so `Cargo.lock` goes back to the pinned commit.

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
