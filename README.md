# nu_plugin_dt

This is a [Nushell](https://nushell.sh/) plugin called "dt". It adds commands for datetimes,
durations and time zones, built on the [Jiff](https://github.com/BurntSushi/jiff) datetime library.

Most commands are a port of Andrew Gallant's [bttf](https://github.com/BurntSushi/bttf) command
line tool, each under the `dt` prefix. dt adds `dt part`, `dt diff`, `dt now`, `dt utcnow` and
`dt to` to those.

What it covers:

- Date math that knows about time zones. Adding `1d` across a daylight saving time change keeps
  the wall clock time, adding `24h` adds exact elapsed time, and adding a month to January 31
  gives the last day of February.
- Durations in years, months, weeks and days, measured against a real calendar instead of
  averaged lengths.
- Formatting and parsing with RFC 9557, RFC 3339, RFC 2822, RFC 9110 and strftime strings,
  including the IANA time zone name.
- Recurrence rules from RFC 5545, the iCalendar `RRULE`, for questions like "the last workday of
  every month".
- Time zone transitions, such as when a zone next changes its offset, and which zones match a
  given offset.
- Tagging, which finds timestamps in log lines, files or command output so you can convert them
  and write them back where they were.

## Installing

dt builds against a commit on Nushell's main branch, whose `date` values are backed by Jiff.
Nushell 0.117.0 and the other releases still use chrono, so dt needs a `nu` built from main while
main is at version 0.117.x. The commit is the `rev` under `[patch.crates-io]` in `Cargo.toml`.

Each [release](https://github.com/fdncred/nu_plugin_dt/releases) has binaries for macOS, Linux
and Windows, on x86_64 and ARM64. [cargo-binstall](https://github.com/cargo-bins/cargo-binstall)
downloads the one for your system into `~/.cargo/bin`:

```nushell
> cargo binstall --git https://github.com/fdncred/nu_plugin_dt nu_plugin_dt
> plugin add ~/.cargo/bin/nu_plugin_dt    # nu_plugin_dt.exe on Windows
> plugin use dt
```

dt isn't on crates.io yet, so `--git` is needed. On any other system, binstall builds from
source, as `cargo install --git https://github.com/fdncred/nu_plugin_dt` does.

To build from a checkout instead:

```nushell
> git clone https://github.com/fdncred/nu_plugin_dt
> cd nu_plugin_dt
> cargo install --path .
```

[docs/installing.md](docs/installing.md) covers the requirements, building against a local
Nushell checkout, the `locale` feature and running the tests.

## Usage

Run `dt` to list every command, and `help dt <command>` for a command's flags and examples. The
examples below assume the system time zone is `America/New_York`, which you can set with
`$env.TZ = 'America/New_York'`. They leave off the `(2 years ago)` that Nushell adds when it
displays a single date.

```nushell
# Adding a month clamps to the end of February
> dt add 1mo '2024-01-31T00:00:00-05:00[America/New_York]'
Thu, 29 Feb 2024 00:00:00 -0500

# Subtracting a day across a daylight saving time change keeps the wall clock time
> dt add '-1d' '2024-03-10T12:00:00-04:00[America/New_York]'
Sat, 9 Mar 2024 12:00:00 -0500

# One instant in several time zones, with each zone's abbreviation
> dt in '2025-03-29T12:33:00-04:00[America/New_York]' Asia/Kolkata Europe/London -f '%H:%M %Z'
╭───┬───────────╮
│ 0 │ 22:03 IST │
│ 1 │ 16:33 GMT │
╰───┴───────────╯

# The duration between two datetimes, rounded to days
> '2019-05-10T09:59:12-07:00' | dt diff '2024-08-07T09:36:42.367322100-05:00' -s day
5y 2mo 28d

# Every standard format at once
> '2025-03-15T10:23:00-04:00[America/New_York]' | dt to
╭─────────┬─────────────────────────────────────────────╮
│ rfc9557 │ 2025-03-15T10:23:00-04:00[America/New_York] │
│ rfc3339 │ 2025-03-15T10:23:00-04:00                   │
│ rfc2822 │ Sat, 15 Mar 2025 10:23:00 -0400             │
│ rfc9110 │ Sat, 15 Mar 2025 14:23:00 GMT               │
╰─────────┴─────────────────────────────────────────────╯

# The next US Thanksgiving, the fourth Thursday of November
> (dt seq yearly '2025-01-01' -m nov -w 4-thu -c 1).0
Thu, 27 Nov 2025 00:00:00 -0500

# Rewrite a timestamp inside a line of text in another time zone
> 'deployed at 2025-03-15T14:23:00Z' | dt tag-lines | dt in Asia/Kolkata | dt untag --substitute
deployed at 2025-03-15T19:53:00+05:30

# List the files in a git repository from least to most recently committed
> ^git ls-files | dt tag-exec git log -n1 --format=%cI | dt sort | dt untag -f '{tag} {data}'
```

Most commands take values as arguments or from the pipeline, and convert columns of a table in
place with `--columns`:

```nushell
> ls | dt in UTC --columns [modified]
```

## Commands

### Datetimes

| Command | Description |
| --- | --- |
| [`dt now`](docs/datetimes.md#dt-now) | The current datetime in the system time zone |
| [`dt utcnow`](docs/datetimes.md#dt-utcnow) | The current datetime in UTC |
| [`dt format`](docs/datetimes.md#dt-format) | Print datetimes in a named format or a strftime string |
| [`dt to`](docs/datetimes.md#dt-to) | Print datetimes in every standard format at once |
| [`dt parse`](docs/datetimes.md#dt-parse) | Parse strings in a named format or a strptime string |
| [`dt add`](docs/datetimes.md#dt-add) | Add durations to datetimes, or subtract them |
| [`dt compare`](docs/datetimes.md#dt-compare) | Keep the datetimes that satisfy an inequality with a reference |
| [`dt sort`](docs/datetimes.md#dt-sort) | Sort datetimes by instant |
| [`dt round`](docs/datetimes.md#dt-round) | Round datetimes to a unit |
| [`dt snap`](docs/datetimes.md#dt-snap) | Find the start or end of a unit for a datetime |
| [`dt start-of`](docs/datetimes.md#dt-start-of) | Find the first instant of a unit |
| [`dt end-of`](docs/datetimes.md#dt-end-of) | Find the last instant of a unit |
| [`dt relative`](docs/datetimes.md#dt-relative) | Resolve `next friday`, `5pm tomorrow` or `1 month ago` |
| [`dt part`](docs/datetimes.md#dt-part) | Extract a unit such as the quarter or ISO week as an integer |
| [`dt seq`](docs/recurrence.md) | Generate datetimes from RFC 5545 recurrence rules |

### Durations

| Command | Description |
| --- | --- |
| [`dt diff`](docs/durations.md#dt-diff) | Measure the duration from each piped datetime to another |
| [`dt since`](docs/durations.md#dt-since) | Measure the duration since datetimes |
| [`dt until`](docs/durations.md#dt-until) | Measure the duration until datetimes |
| [`dt duration-balance`](docs/durations.md#dt-duration-balance) | Change the largest unit of a duration |
| [`dt duration-round`](docs/durations.md#dt-duration-round) | Round a duration |
| [`dt duration-format`](docs/durations.md#dt-duration-format) | Format a duration as friendly text, e.g. `1h 30m` |
| [`dt duration-iso8601`](docs/durations.md#dt-duration-iso8601) | Format a duration as ISO 8601, e.g. `PT1H30M` |

### Time zones

| Command | Description |
| --- | --- |
| [`dt in`](docs/time-zones.md#dt-in) | Convert datetimes into a time zone, or one datetime into several |
| [`dt tz-list`](docs/time-zones.md#dt-tz-list) | List the available IANA time zones |
| [`dt tz-compatible`](docs/time-zones.md#dt-tz-compatible) | List the time zones that match a datetime's offset |
| [`dt tz-next`](docs/time-zones.md#dt-tz-next) | Find the next time zone transition after datetimes |
| [`dt tz-prev`](docs/time-zones.md#dt-tz-prev) | Find the previous time zone transition before datetimes |
| [`dt tz-seq`](docs/time-zones.md#dt-tz-seq) | List the transitions after, or before, a datetime |

### Tagged data

| Command | Description |
| --- | --- |
| [`dt tag-lines`](docs/tagged-data.md#dt-tag-lines) | Tag each line with the datetimes or patterns found in it |
| [`dt tag-files`](docs/tagged-data.md#dt-tag-files) | Tag file paths with the datetimes or patterns found in each file |
| [`dt tag-exec`](docs/tagged-data.md#dt-tag-exec) | Tag file paths with the output of a command run for each one |
| [`dt tag-stat`](docs/tagged-data.md#dt-tag-stat) | Tag file paths with their modified, accessed or created datetimes |
| [`dt untag`](docs/tagged-data.md#dt-untag) | Turn tagged data back into data, substituting or formatting the tags |

`dt duration`, `dt tz` and `dt tag` print the commands in their group as a table.

## Documentation

- [Installing](docs/installing.md): requirements, the `locale` feature and the tests.
- [Input](docs/input.md): the datetime forms dt reads, arguments versus the pipeline, tables,
  quoting and the system time zone.
- [Datetimes](docs/datetimes.md): formatting, parsing, arithmetic, comparing, rounding and
  extracting parts.
- [Durations](docs/durations.md): duration forms, measuring between datetimes, balancing,
  rounding and formatting durations.
- [Time zones](docs/time-zones.md): time zone forms, conversion and transitions.
- [Recurrence](docs/recurrence.md): `dt seq` and its RFC 5545 rules.
- [Tagged data](docs/tagged-data.md): the tag commands and the commands that read tagged data.
- [Formats](docs/formats.md): named formats, strftime directives, padding and locales.
- [Units and rounding](docs/units.md): unit names and aliases, `dt part` units and rounding
  modes.

## Credits

The commands, parsers and tag engine are ported from [bttf](https://github.com/BurntSushi/bttf)
by Andrew Gallant, and every calculation is done by
[Jiff](https://github.com/BurntSushi/jiff). dt is released under the [MIT license](LICENSE).
