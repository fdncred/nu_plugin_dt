# Durations

Commands that measure, balance, round and format durations. The examples assume
`$env.TZ = 'America/New_York'`.

## Duration forms

dt reads a duration in any of these forms:

| Form | Examples | Notes |
| --- | --- | --- |
| Jiff's friendly format | `1h30m`, `2h 30m`, `11.75h`, `1 year, 2 days`, `5 days ago`, `'-1d'` | Described in the [Jiff docs](https://docs.rs/jiff/1/jiff/fmt/friendly/index.html) |
| ISO 8601 | `P1DT2H`, `PT1H30M`, `'-P1D'`, `p1d` | A leading `P` or `p`, after an optional sign, selects ISO 8601 |
| ISO 8601 time part | `T1h`, `T1h30m` | A leading `T` and a digit mean ISO 8601 with the `P` left off, so `T1h` is `PT1H` |
| Nushell `duration` | `90min`, `1day`, `(-1hr)` | An exact number of nanoseconds, so `1day` becomes `24h` |

A negative duration is written with a leading `-` or a trailing `ago`. Quote a leading `-`, or
Nushell reads it as a flag. Quote durations such as `'1wk'` too, or Nushell may read them as its
own exact durations and `1wk` becomes 168 hours.

Unit names and their abbreviations are listed in [units.md](units.md#calendar-and-time-units).

## Calendar units need a datetime

Years, months, weeks and days are calendar units. Their length depends on where they fall:
months have 28 to 31 days, years have 365 or 366, and a day is 23 or 25 hours long when daylight
saving time starts or ends. Hours and smaller units always have the same length.

So a command that converts between calendar units and time units needs a datetime to measure
from. `dt duration-balance`, `dt duration-round`, `dt since` and `dt until` take it in
`-r/--relative`, which defaults to now. `dt diff` measures from the piped datetime.

```nushell
> dt duration-balance '366d' -r '2025-01-15'
1y 1d

> dt duration-balance '366d' -r '2024-01-15'
1y

> dt duration-balance '1d' -l hour -r '2025-03-09T00-05[America/New_York]'
23h
```

## What comes back

Without `-l/--largest`, a duration with only hours and smaller units comes back as a Nushell
`duration`, which Nushell displays in its own units. A duration with years, months, weeks or days
comes back as text in the friendly format, because a Nushell `duration` cannot hold units of
varying length.

With `-l/--largest`, or `--as` and `-b/--biggest` for `dt diff`, the duration always comes back as
text in exactly the units asked for.

```nushell
> '2025-03-15T10:00:00Z' | dt diff '2025-03-15T12:30:00Z'
2hr 30min

> '2025-03-15T10:00:00Z' | dt diff '2025-03-15T12:30:00Z' -l minute
150m
```

The friendly text is valid input, so it can be piped into any dt command that takes a duration.

## `dt diff`

Measure the duration from each piped datetime to the argument. It is positive when the argument
is later, as in SQL's `DATEDIFF`. Calendar units count in the piped datetime's time zone.

```nushell
> <datetime> | dt diff {flags} <datetime>
```

| Flag | Description |
| --- | --- |
| `-s, --smallest <unit>` | The smallest unit (default: nanosecond) |
| `-l, --largest <unit>` | The largest unit (default: year) |
| `-b, --biggest <unit>` | Another name for `-l/--largest`, from the original dt |
| `-a, --as <unit>` | Measure in this one unit, the same as giving it to `-s` and `-l` |
| `-m, --mode <mode>` | How to round to the smallest unit (default: half-expand) |
| `-i, --increment <int>` | Round to a multiple of the smallest unit (default: 1) |
| `--columns <cell-paths>` | Convert these columns of a piped table in place |

```nushell
> '2019-05-10T09:59:12-07:00' | dt diff '2024-08-07T09:36:42.367322100-05:00'
5y 2mo 27d 21h 37m 30s 367ms 322µs 100ns

> '2019-05-10T09:59:12-07:00' | dt diff '2024-08-07T09:36:42.367322100-05:00' -s day
5y 2mo 28d

> '2019-05-10T09:59:12-07:00' | dt diff '2024-08-07T09:36:42.367322100-05:00' --as hr
45982h

> '2017-08-25' | dt diff '2024-07-01'
6y 10mo 6d

> ['2025-01-01T00:00:00Z' '2025-06-01T00:00:00Z'] | dt diff '2025-03-01T00:00:00Z'
╭───┬─────────╮
│ 0 │ 2mo     │
│ 1 │ 3mo ago │
╰───┴─────────╯
```

## `dt since`

Measure the duration since datetimes, from now or from `-r/--relative`. It is `dt until` with the
result negated.

```nushell
> dt since {flags} ...(datetimes)
```

| Flag | Description |
| --- | --- |
| `-r, --relative <datetime>` | The datetime the durations are measured from or to (default: now) |
| `-l, --largest <unit>` | The largest unit (default: hour) |
| `--columns <cell-paths>` | Convert these columns of a piped table in place |

The largest unit defaults to hours, which makes the result reversible: adding the duration to the
datetime gives back the relative datetime. Calendar units from `-l` are not always reversible.

```nushell
> dt since -r '2025-03-15T10:23:00-04:00[America/New_York]' '2019-02-03T22:30-05[America/New_York]'
318wk 5day 10hr 53min

> dt since -l year -r '2025-03-15T10:23:00-04:00[America/New_York]' '2019-02-03T22:30-05[America/New_York]'
6y 1mo 11d 11h 53m

# 2024-04-30 plus 1mo is 2024-05-30, not 2024-05-31
> dt since -l month -r '2024-05-31' '2024-04-30'
1mo

> ['2025-01-01T00:00:00Z' '2025-02-01T00:00:00Z'] | dt since -l day -r '2025-03-01T00:00:00Z'
╭───┬─────╮
│ 0 │ 59d │
│ 1 │ 28d │
╰───┴─────╯
```

## `dt until`

Measure the duration until datetimes, from now or from `-r/--relative`. It takes the same flags
as `dt since`.

```nushell
> dt until {flags} ...(datetimes)
```

```nushell
> dt until -r '2025-03-15T10:23:00-04:00[America/New_York]' '2038-01-19T03:14:08Z'
670wk 2day 12hr 51min 8sec

> dt until -l year -r '2025-01-01' '2025-06-30' '2026-01-01'
╭───┬─────────╮
│ 0 │ 5mo 29d │
│ 1 │ 1y      │
╰───┴─────────╯

# Days count in the reference's time zone; the unquoted literal is UTC midnight
> dt until 2026-12-25 -l day -r '2026-11-28T10:00:00-06:00[America/Chicago]'
26d 8h

# Days left until next Friday
> dt until 'next friday' | dt duration-round -s day
```

## `dt duration-balance`

Move a duration's value into a different largest unit, carrying between units. It never rounds:
units below the result's smallest unit are kept.

```nushell
> dt duration-balance {flags} ...(durations)
```

| Flag | Description |
| --- | --- |
| `-l, --largest <unit>` | The largest unit (default: year) |
| `-r, --relative <datetime>` | The datetime calendar units are measured from (default: now) |
| `--columns <cell-paths>` | Convert these columns of a piped table in place |

```nushell
> dt duration-balance '2h30m10s' -l seconds
9010s

> dt duration-balance '2h30m10.123s' -l seconds
9010s 123ms

> [1day 90min] | dt duration-balance -l minute
╭───┬───────╮
│ 0 │ 1440m │
│ 1 │ 90m   │
╰───┴───────╯
```

`dt duration-round` does everything this command does and also rounds.

## `dt duration-round`

Round a duration to a smallest unit, and optionally balance it up to a largest unit.

```nushell
> dt duration-round {flags} ...(durations)
```

| Flag | Description |
| --- | --- |
| `-s, --smallest <unit>` | The smallest unit (default: nanosecond, which does not round) |
| `-l, --largest <unit>` | The largest unit (default: the largest non-zero unit of the duration) |
| `-m, --mode <mode>` | How to round (default: half-expand) |
| `-i, --increment <int>` | Round to a multiple of the smallest unit (default: 1) |
| `-r, --relative <datetime>` | The datetime calendar units are measured from (default: now) |
| `--columns <cell-paths>` | Convert these columns of a piped table in place |

```nushell
> dt duration-round '2h30m10s' -s minute
2hr 30min

> dt duration-round '2h30m10s' -s minute -m expand
2hr 31min

> dt duration-round '2h37m' -s minute -i 15
2hr 30min

> dt duration-round '4000h' -l year -s day -r '2025-01-01'
5mo 16d
```

Rounding follows daylight saving time. 11.75 hours is less than half of a 24 hour day, but more
than half of the 23 hour day when New York sprang forward:

```nushell
> dt duration-round '11.75h' -s day -r '2025-03-10[America/New_York]'
0sec

> dt duration-round '11.75h' -s day -r '2025-03-09[America/New_York]'
1d
```

## `dt duration-format`

Format durations as text in Jiff's friendly format. Everything it prints can be read back as a
duration.

```nushell
> dt duration-format {flags} ...(durations)
```

| Flag | Description |
| --- | --- |
| `-d, --designator <style>` | Unit names: `compact` (`y`, the default), `short` (`yr`, `yrs`) or `verbose` (`year`, `years`) |
| `-s, --spacing <style>` | Spaces: `units` (between units, the default), `none`, or `units-and-designators` |
| `--sign <style>` | `auto` (the default), `prefix` (`-` when negative), `force-prefix` (always `+` or `-`) or `suffix` (`ago` when negative) |
| `-f, --fractional <unit>` | Write this time unit, hour down to microsecond, with a fraction instead of smaller units |
| `--comma` | Add a comma after each unit, e.g. `5y, 1d` |
| `--hms` | Write the time units as `HH:MM:SS`, after any calendar units |
| `--pad <int>` | Pad each value with zeroes to this many digits |
| `--precision <int>` | Fractional digits, 0 to 9; `auto` (the default) uses as many as needed |
| `--zero-unit <unit>` | The unit for a zero-length duration (default: second) |
| `--columns <cell-paths>` | Convert these columns of a piped table in place |

```nushell
> dt duration-format '75y5mo22d' -s units-and-designators -d verbose --comma
75 years, 5 months, 22 days

> dt duration-format '1y2mo3h' -d short
1yr 2mos 3hrs

> dt duration-format '30s123ms456us789ns' -f secs --precision 3
30.123s

> dt duration-format '5d2h30m10s' --hms
5d 02:30:10

> dt duration-format '-1h2m' --sign prefix
-1h 2m

> [90min 36hr] | dt duration-format -f hour
╭───┬──────╮
│ 0 │ 1.5h │
│ 1 │ 36h  │
╰───┴──────╯
```

## `dt duration-iso8601`

Format durations as ISO 8601 text.

```nushell
> dt duration-iso8601 {flags} ...(durations)
```

| Flag | Description |
| --- | --- |
| `-l, --lowercase` | Use lowercase unit designators, a non-standard extension |
| `--columns <cell-paths>` | Convert these columns of a piped table in place |

ISO 8601 has no units below seconds, so smaller units become fractional seconds. Weeks may be
mixed with other units, which Temporal's extension of ISO 8601 allows but strict ISO 8601 does
not. Remove weeks first with `dt duration-balance` or `dt duration-round` if you need strict
output.

```nushell
> dt duration-iso8601 '75y5mo22d5h30m12s'
P75Y5M22DT5H30M12S

> dt duration-iso8601 -l '75y5mo22d5h30m12s'
P75y5m22dT5h30m12s

> dt duration-iso8601 '123ms456us789ns'
PT0.123456789S

> [90min 1day] | dt duration-iso8601
╭───┬─────────╮
│ 0 │ PT1H30M │
│ 1 │ PT24H   │
╰───┴─────────╯
```

## `dt duration`

Print the commands in this group as a table of names and descriptions.

```nushell
> dt duration
```
