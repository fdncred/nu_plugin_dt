# Installing

## Requirements

- Rust 1.98.1 or newer, the `rust-version` in `Cargo.toml`. Only needed to build from source.
- [Nushell](https://github.com/nushell/nushell) 0.118.x. Nushell refuses to load a plugin built for a
  different minor version.

Nushell 0.118.0 is the first release that backs its `date` values with Jiff, as dt does.

## Install a release

Each [release](https://github.com/fdncred/nu_plugin_dt/releases) has binaries for macOS, Linux
and Windows, on x86_64 and ARM64. [cargo-binstall](https://github.com/cargo-bins/cargo-binstall)
downloads the one for your system into `~/.cargo/bin`:

```nushell
> cargo binstall --git https://github.com/fdncred/nu_plugin_dt nu_plugin_dt
```

`--git` has binstall read the package metadata from the repository, so it works without a crates.io
version. On a system without a release binary, binstall builds from source, as
`cargo install --git https://github.com/fdncred/nu_plugin_dt` does.

## Build and install

```nushell
> git clone https://github.com/fdncred/nu_plugin_dt
> cd nu_plugin_dt
> cargo install --path .
```

`cargo install` puts `nu_plugin_dt` in `~/.cargo/bin`.

## Build against a local Nushell checkout

To try dt against changes in a Nushell checkout next to this repository, override the
released crates with a `.cargo/config.toml` in this repository, which Git ignores:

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
before committing, so `Cargo.lock` goes back to the released crates.

Cargo ignores a `[patch]` entry whose version doesn't satisfy the requirement in `Cargo.toml` and
prints a warning that it wasn't used, so a checkout on a newer minor version needs those raised too.

## Register the plugin

Start `nu` and add the plugin to its registry:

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
