# Releasing nu_plugin_dt

Pushing a version tag such as `v0.4.0` starts the release.
`.github/workflows/release.yml` builds `nu_plugin_dt` for six targets with
[dist](https://github.com/axodotdev/cargo-dist) and publishes the GitHub
release. dt doesn't go to crates.io yet. The crates.io section says why.

Run these from the repository's root. Set the version once, and the
commands below use it:

```nu
let v = "0.4.0"
```

## 1. Set the version

- Change `version` in `Cargo.toml` to the new version.
- To build against a newer Nushell, change the `rev` in all five
  `[patch.crates-io]` entries in `Cargo.toml` to the new commit. They must
  all match. This prints the commit at the tip of Nushell's main branch:

  ```nu
  git ls-remote https://github.com/nushell/nushell refs/heads/main
  ```

  If main has moved to a new minor version, change the Nushell
  requirements in `Cargo.toml` and the version in the Installing sections
  of `README.md` and `docs/installing.md` to match. Then run
  `cargo test`.
- Build, so `Cargo.lock` picks up the new version, then commit both files
  and push `main`:

```nu
cargo build
git add Cargo.toml Cargo.lock
git commit -m $"Release ($v)"
git push origin main
```

## 2. Tag and push the tag

The tag is the version with a `v` in front. Pushing it starts the workflow.

```nu
git tag -m Release $"v($v)" main
git push origin $"v($v)"
```

If the tag doesn't match the version in `Cargo.toml`, dist stops with an
error and publishes nothing.

## 3. Watch the workflow

```nu
gh run watch --repo fdncred/nu_plugin_dt
```

Each target builds on its own machine:

| Target                      | Machine                     |
| --------------------------- | --------------------------- |
| `aarch64-apple-darwin`      | `macos-latest`              |
| `x86_64-apple-darwin`       | `macos-latest`, cross-built |
| `aarch64-unknown-linux-gnu` | `ubuntu-22.04-arm`          |
| `x86_64-unknown-linux-gnu`  | `ubuntu-22.04`              |
| `aarch64-pc-windows-msvc`   | `windows-11-vs2026-arm`     |
| `x86_64-pc-windows-msvc`    | `windows-2022`              |

## 4. Check the release page

`https://github.com/fdncred/nu_plugin_dt/releases/tag/v<version>` should
have:

- `nu_plugin_dt-aarch64-apple-darwin.tar.xz`
- `nu_plugin_dt-x86_64-apple-darwin.tar.xz`
- `nu_plugin_dt-aarch64-unknown-linux-gnu.tar.xz`
- `nu_plugin_dt-x86_64-unknown-linux-gnu.tar.xz`
- `nu_plugin_dt-aarch64-pc-windows-msvc.zip`
- `nu_plugin_dt-x86_64-pc-windows-msvc.zip`
- `nu_plugin_dt-installer.sh` and `nu_plugin_dt-installer.ps1`
- a `.sha256` file for each archive, `sha256.sum`, `source.tar.gz` and
  `dist-manifest.json`

## 5. Test the download

Install into a scratch folder, so the `nu_plugin_dt` in `~/.cargo/bin`
stays as it is. `--disable-strategies compile` makes binstall fail when it
can't find the download, instead of quietly building from source.

```nu
cargo binstall --git https://github.com/fdncred/nu_plugin_dt nu_plugin_dt --install-path /tmp/dt-release --no-track --disable-strategies compile
```

Then run it with a registry of its own, so your registered plugins stay
as they are. Use a `nu` built from the commit in `[patch.crates-io]`:

```nu
nu --plugin-config /tmp/dt-release/registry.msgpackz --plugins '[/tmp/dt-release/nu_plugin_dt]'
```

Inside that `nu`, `dt add 1mo '2024-01-31T00:00:00-05:00[America/New_York]'`
should return 29 February 2024, and `version` in `plugin list` should be
the new version.

## If a build fails

dist publishes nothing unless every build succeeds, so the tag can be
used again. Delete it here and on GitHub, fix the problem, commit, push
`main`, and go back to step 2.

```nu
git tag -d $"v($v)"
git push origin --delete $"v($v)"
```

## crates.io

Not yet. A published crate loses its `[patch.crates-io]` section, so it
would build against the chrono-based Nushell crates on crates.io and fail.
Once a Nushell release ships Jiff-based dates, drop the patch, depend on
that release, and publish after step 5, so every version on crates.io has
its binaries:

```nu
cargo publish
```

Then `cargo binstall nu_plugin_dt` works without `--git`, and the README's
Installing section can say so.

## How the pieces fit

- dist writes `.github/workflows/release.yml` from `dist-workspace.toml`.
  Don't edit the workflow. Change `dist-workspace.toml` and run
  `dist generate` with the dist version its `cargo-dist-version` pins.
  `dist generate --check` says whether the workflow is out of date.
- Both macOS builds run on `macos-latest`, set in
  `[dist.github-custom-runners]`. dist's own defaults are pinned images
  that GitHub retires.
- Pull requests run only `dist plan`. Nothing builds or publishes until a
  tag is pushed.
- `[profile.dist]` in `Cargo.toml` is the profile release builds use: the
  release profile with thin LTO and symbols stripped.
- Every job resolves the Nushell crates from the git commit in
  `[patch.crates-io]`, so CI needs no Nushell checkout. A
  `.cargo/config.toml` that points them at `../nushell` is git-ignored and
  never reaches CI. `docs/installing.md` shows how to write one.
- `cargo binstall --git` reads `[package.metadata.binstall]` from
  `Cargo.toml` on `main` and downloads the archive for the user's platform
  from the GitHub release whose tag matches the version there. The archive
  names and layout must match what dist builds: the binary sits in a
  folder named after the archive, except in the Windows zips, which have
  no folder. Between pushing `main` in step 1 and the release finishing,
  binstall finds no archive and builds from source.
