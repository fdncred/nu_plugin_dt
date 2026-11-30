# Datetimes

Commands that get, format, parse, change and inspect datetimes. The examples assume
`$env.TZ = 'America/New_York'`. See [input.md](input.md) for the datetime forms these commands
read.

`dt in`, which converts between time zones, is in [time-zones.md](time-zones.md#dt-in). `dt seq`,
which generates datetimes from recurrence rules, has its own page,
[recurrence.md](recurrence.md).

## `dt now`

Return the current datetime in the system time zone: `$env.TZ` when it is set, otherwise the
operating system's.

```nushell
> dt now
> with-env {TZ: Asia/Tokyo} { dt now }
> dt now | dt part quarter
```

## `dt utcnow`

Return the current datetime in UTC.

```nushell
> dt utcnow
> dt utcnow | dt format -f rfc3339
```

## `dt format`

Print datetimes as text in a named format or a strftime string.

```nushell
> dt format {flags} ...(datetimes)
```

| Flag | Description |
| --- | --- |
| `-f, --format <format>` | `rfc9557` (the default), `rfc3339`, `rfc2822`, `rfc9110`, or a strftime string such as `'%Y-%m-%d %H:%M:%S %Z'` |
| `-z, --time-zone <zone>` | Convert each datetime to this time zone before formatting, so `%Z`, `%Q` and `rfc9557` show its name |
| `-l, --list` | List every named format and directive with its text now, instead of formatting |
| `--columns <cell-paths>` | Convert these columns of a piped table in place |

Without `-f`, a first argument that is a format is the format, as in Nushell's `format date`.
Any string containing `%` counts as a strftime format. [formats.md](formats.md) lists every
directive.

```nushell
> dt format -f '%B %d, %Y' '2025-03-15T10:23:00-04:00[America/New_York]'
March 15, 2025

> '07/09/24' | dt format %A
Tuesday

> dt format rfc2822 '2025-03-15T14:23:00Z'
Sat, 15 Mar 2025 14:23:00 +0000

> dt format -f '%A %Y-%m-%d %H:%M:%S %:z %Z %Q' '2025-03-15T10:23:00-04:00[America/New_York]'
Saturday 2025-03-15 10:23:00 -04:00 EDT America/New_York

> '2025-03-15T10:23:00-04:00[America/New_York]' | dt format -z Asia/Kolkata -f '%Y-%m-%d %H:%M %Z'
2025-03-15 19:53 IST

> [[file changed]; [a.txt '2025-03-15T14:23:00Z']] | dt format -f '%Y-%m-%d' --columns [changed]
╭───┬───────┬────────────╮
│ # │ file  │  changed   │
├───┼───────┼────────────┤
│ 0 │ a.txt │ 2025-03-15 │
╰───┴───────┴────────────╯
```

Nushell dates keep only a UTC offset, so a datetime that went through a Nushell date has lost
its zone name. Pass `-z` to name the zone again:

```nushell
> dt now | dt format -z system
```

## `dt to`

Print each datetime in every standard format at once, as a record.

```nushell
> dt to {flags} ...(datetimes)
```

```nushell
> dt to '2025-03-15T10:23:00-04:00[America/New_York]'
╭─────────┬─────────────────────────────────────────────╮
│ rfc9557 │ 2025-03-15T10:23:00-04:00[America/New_York] │
│ rfc3339 │ 2025-03-15T10:23:00-04:00                   │
│ rfc2822 │ Sat, 15 Mar 2025 10:23:00 -0400             │
│ rfc9110 │ Sat, 15 Mar 2025 14:23:00 GMT               │
╰─────────┴─────────────────────────────────────────────╯

> ('2025-03-15T14:23:00Z' | dt to).rfc2822
Sat, 15 Mar 2025 14:23:00 +0000
```

## `dt parse`

Parse strings as datetimes in a named format or a strptime string.

```nushell
> dt parse {flags} ...(strings)
```

| Flag | Description |
| --- | --- |
| `-f, --format <format>` | `rfc9557` (the default), `rfc3339`, `rfc2822`, `rfc9110`, `flexible`, or a strptime string such as `'%m/%d/%y'` |
| `-i, --ignore-invalid` | Drop strings that don't parse instead of failing |
| `-r, --relative <datetime>` | The datetime that `-f flexible` resolves relative forms against (default: now) |
| `--columns <cell-paths>` | Convert these columns of a piped table in place |

`-f flexible` accepts every form an argument accepts, including `1 hour ago` and `next friday`.
When a strptime format yields no offset or time zone, the result is in the system time zone. The
directives are the same as `dt format`'s, except that `%c`, `%r`, `%X`, `%x` and `%Z` only format,
and `%n` and `%t` match any whitespace.

```nushell
> dt parse -f '%m/%d/%y' 03/15/25
Sat, 15 Mar 2025 00:00:00 -0400

> dt parse -f '%Y-%m-%d %Q' '2025-03-15 Australia/Tasmania'
Sat, 15 Mar 2025 00:00:00 +1100

> dt parse -f '%s' 999999999
Sun, 9 Sep 2001 01:46:39 +0000

> dt parse -f '%G-W%V-%u' 2025-W12-1
Mon, 17 Mar 2025 00:00:00 -0400

> '1 hour ago' | dt parse -f flexible -r '2025-03-15T10:23:00-04:00[America/New_York]'
Sat, 15 Mar 2025 09:23:00 -0400

> ['2025-03-15T10:23:00-04:00[America/New_York]' 'garbage'] | dt parse --ignore-invalid | dt format -z America/New_York
╭───┬─────────────────────────────────────────────╮
│ 0 │ 2025-03-15T10:23:00-04:00[America/New_York] │
╰───┴─────────────────────────────────────────────╯
```

## `dt add`

Add a duration to datetimes, or several durations to one datetime. Subtract with a negative
duration such as `'-1d'` or `1d ago`.

```nushell
> dt add {flags} <duration-or-datetime> ...(values)
```

The first argument decides the shape. A duration first adds it to every datetime after it, or to
the piped datetimes. A datetime first adds every duration after it to that datetime.

Arithmetic follows the time zone. Adding years, months, weeks or days keeps the wall clock time
across daylight saving time changes. Adding hours and smaller units adds exact elapsed time.
Adding months clamps to the end of a shorter month.

```nushell
> '2017-08-25' | dt add 1d
Sat, 26 Aug 2017 00:00:00 -0400

> '2017-08-25T12:00:00' | dt add T1h
Fri, 25 Aug 2017 13:00:00 -0400

> dt add 1mo '2024-01-31T00:00:00-05:00[America/New_York]'
Thu, 29 Feb 2024 00:00:00 -0500

> dt add '2024-01-31T00:00:00-05:00[America/New_York]' 1w '1 year 2 days' | dt format -z America/New_York
╭───┬─────────────────────────────────────────────╮
│ 0 │ 2024-02-07T00:00:00-05:00[America/New_York] │
│ 1 │ 2025-02-02T00:00:00-05:00[America/New_York] │
╰───┴─────────────────────────────────────────────╯

> dt add '-1d' '2024-03-10T12:00:00-04:00[America/New_York]'
Sat, 9 Mar 2024 12:00:00 -0500

# Apia skipped 2011-12-30 when it moved across the date line
> dt add '2011-12-31[Pacific/Apia]' '-1ns' | dt format -z Pacific/Apia
2011-12-29T23:59:59.999999999-10:00[Pacific/Apia]

> {name: renewal, due: '2025-01-31T00:00:00Z'} | dt add 1mo --columns [due] | dt format -f rfc3339 --columns [due]
╭──────┬───────────────────────────╮
│ name │ renewal                   │
│ due  │ 2025-02-28T00:00:00+00:00 │
╰──────┴───────────────────────────╯
```

## `dt compare`

Keep only the datetimes that satisfy an inequality with a reference datetime.

```nushell
> dt compare {flags} <op> <reference> ...(datetimes)
```

`op` is one of `eq`, `ne`, `lt`, `gt`, `le` or `ge`. Datetimes compare by instant, so the same
moment in two time zones is equal.

| Flag | Description |
| --- | --- |
| `--all` | For tagged data, keep a record only when every tag satisfies the inequality |
| `--columns <cell-paths>` | Keep the table rows whose cells satisfy the inequality, unchanged |

```nushell
> dt compare gt '2025-03-01' '2025-02-28' '2025-03-02' | dt format -z system
╭───┬─────────────────────────────────────────────╮
│ 0 │ 2025-03-02T00:00:00-05:00[America/New_York] │
╰───┴─────────────────────────────────────────────╯

> ['2025-03-01T05:00:00Z' '2025-03-01T00:00:00-05:00' '2025-02-28T00:00:00Z'] | dt compare eq '2025-03-01T00:00:00-05:00[America/New_York]' | dt format -f rfc3339
╭───┬───────────────────────────╮
│ 0 │ 2025-03-01T05:00:00+00:00 │
│ 1 │ 2025-03-01T00:00:00-05:00 │
╰───┴───────────────────────────╯

> [[id seen]; [1 '2025-01-01T00:00:00Z'] [2 '2025-06-01T00:00:00Z']] | dt compare gt '2025-03-01T00:00:00Z' --columns [seen]
╭───┬────┬──────────────────────╮
│ # │ id │         seen         │
├───┼────┼──────────────────────┤
│ 0 │  2 │ 2025-06-01T00:00:00Z │
╰───┴────┴──────────────────────╯
```

For tagged data, tags that fail the inequality are removed and the record is kept while at least
one tag remains. See [tagged-data.md](tagged-data.md#filtering-and-sorting).

## `dt sort`

Sort datetimes by instant, whatever their offsets.

```nushell
> dt sort {flags} ...(datetimes)
```

| Flag | Description |
| --- | --- |
| `-r, --reverse` | Sort from newest to oldest |
| `--columns <cell-paths>` | Sort table rows by these cells, keeping the rows unchanged |

```nushell
> dt sort '2025-03-15T10:23:00-04:00' '2025-01-01T00:00:00Z' '2025-03-15T13:00:00Z' | dt format -f rfc3339
╭───┬───────────────────────────╮
│ 0 │ 2025-01-01T00:00:00+00:00 │
│ 1 │ 2025-03-15T13:00:00+00:00 │
│ 2 │ 2025-03-15T10:23:00-04:00 │
╰───┴───────────────────────────╯

> (dt sort '2025-07-04T09:00:00-04:00' '2025-03-15T10:23:00-04:00' '2025-12-25T00:00:00Z').0
Sat, 15 Mar 2025 10:23:00 -0400

> dt sort tomorrow yesterday today
```

## `dt round`

Round datetimes to a unit.

```nushell
> dt round {flags} ...(datetimes)
```

| Flag | Description |
| --- | --- |
| `-s, --smallest <unit>` | The unit to round to (default: nanosecond, which does not round) |
| `-m, --mode <mode>` | How to round (default: half-expand, half away from zero) |
| `-i, --increment <int>` | Round to a multiple of the unit, which must divide the next larger unit evenly (default: 1) |
| `--columns <cell-paths>` | Convert these columns of a piped table in place |

Days are rounded with their real length, so the halfway point of a 23 hour day comes 11.5
hours after it starts. As an
extension of bttf, which stops at days, `week`, `month` and `year` round to the nearest Monday,
first of the month or January 1st. The rounding modes are in [units.md](units.md#rounding-modes).

```nushell
> dt round -s day '2025-03-05T12:01'
Thu, 6 Mar 2025 00:00:00 -0500

> dt round -s day -m trunc '2025-03-05T12:01'
Wed, 5 Mar 2025 00:00:00 -0500

> dt round -s minute -i 30 '2025-03-05T12:15'
Wed, 5 Mar 2025 12:30:00 -0500

# 2025-03-09 was only 23 hours long in New York, so 12:15 rounds down
> dt round -s day '2025-03-09T12:15[America/New_York]'
Sun, 9 Mar 2025 00:00:00 -0500

> ['2025-02-15T12:00:00Z' '2025-07-03T00:00:00Z'] | dt round -s month -m floor | dt format -f rfc3339
╭───┬───────────────────────────╮
│ 0 │ 2025-02-01T00:00:00+00:00 │
│ 1 │ 2025-07-01T00:00:00+00:00 │
╰───┴───────────────────────────╯
```

## `dt snap`

Find the first instant of a unit for each datetime, or the last instant with `-e/--end`.

```nushell
> dt snap {flags} <unit> ...(datetimes)
```

| Flag | Description |
| --- | --- |
| `-e, --end` | Find the end of the unit instead of the start |
| `--columns <cell-paths>` | Convert these columns of a piped table in place |

The units are `year`, `month`, `week-sunday`, `week-monday`, `day`, `hour`, `minute`, `second`,
`millisecond` and `microsecond`. The end of a unit is its last nanosecond.

```nushell
> dt snap day '2024-01-15T12:30:00Z'
Mon, 15 Jan 2024 00:00:00 +0000

> dt snap day '2024-01-15T12:30:00Z' --end | dt format -f rfc3339
2024-01-15T23:59:59.999999999+00:00

> dt snap year '2024-07-04T09:00-04[America/New_York]'
Mon, 1 Jan 2024 00:00:00 -0500
```

## `dt start-of`

The same as `dt snap`.

```nushell
> dt start-of {flags} <unit> ...(datetimes)
```

```nushell
> dt start-of week-sunday '2025-04-02T10:15-04[America/New_York]'
Sun, 30 Mar 2025 00:00:00 -0400

> dt start-of week-monday '2025-04-02T10:15-04[America/New_York]'
Mon, 31 Mar 2025 00:00:00 -0400

# Sao Paulo skipped midnight when daylight saving time began, so the day starts at 01:00
> dt start-of day '2015-10-18T12:00[America/Sao_Paulo]'
Sun, 18 Oct 2015 01:00:00 -0200
```

## `dt end-of`

The same as `dt snap --end`.

```nushell
> dt end-of {flags} <unit> ...(datetimes)
```

```nushell
> dt end-of month '2024-02-10T08:00-05[America/New_York]'
Thu, 29 Feb 2024 23:59:59 -0500

> dt end-of hour '2025-04-02T10:15:30-04[America/New_York]' | dt format -z America/New_York
2025-04-02T10:59:59.999999999-04:00[America/New_York]
```

## `dt relative`

Resolve a relative description, such as `this monday`, `5pm tomorrow` or `1 week ago`, against
reference datetimes. With no datetimes, it resolves against now.

```nushell
> dt relative {flags} <relative-description> ...(datetimes)
```

`this <weekday>` is the reference day if it is that weekday, otherwise the next one.
`last <weekday>` and `next <weekday>` look up to a week back or forward. The keywords `today`,
`tomorrow` and `yesterday` give the first instant of the day.

```nushell
> dt relative 'this monday' '2025-04-22'
Mon, 28 Apr 2025 00:00:00 -0400

> dt relative '5pm next wed' '2025-03-15T10:23:00-04:00[America/New_York]'
Wed, 19 Mar 2025 17:00:00 -0400

> dt relative '1 month ago' '2025-03-31T12:00:00-04:00[America/New_York]'
Fri, 28 Feb 2025 12:00:00 -0500

> ['2025-03-15T10:23:00-04:00[America/New_York]' '2025-12-31T23:00:00-05:00[America/New_York]'] | dt relative tomorrow | dt format -z America/New_York
╭───┬─────────────────────────────────────────────╮
│ 0 │ 2025-03-16T00:00:00-04:00[America/New_York] │
│ 1 │ 2026-01-01T00:00:00-05:00[America/New_York] │
╰───┴─────────────────────────────────────────────╯

> dt relative 'last friday'
```

## `dt part`

Extract one unit from datetimes as an integer.

```nushell
> dt part {flags} (unit) ...(datetimes)
```

| Flag | Description |
| --- | --- |
| `-l, --list` | List every unit with its aliases and its value now |
| `--columns <cell-paths>` | Convert these columns of a piped table in place |

Units are read in each datetime's own time zone. To read them in another zone, convert with
`dt in` first. The units include the quarter, ISO week and year, day of the year, weekday, UTC
offset and Unix time; [units.md](units.md#dt-part-units) lists them all with their aliases,
including SQL `DATEPART` names such as `yyyy`, `qq` and `dw`. `m` and `w` are refused as
ambiguous: SQL reads them as month and weekday, while dt's other commands read them as minute and
week.

```nushell
> dt part quarter '2025-08-14T10:15:00-04:00[America/New_York]'
3

> dt part day-of-year '2024-12-31T00:00:00-05:00[America/New_York]'
366

# January 1, 2027 is still in week 53 of 2026
> dt part week '2027-01-01T12:00:00-05:00[America/New_York]' '2027-01-04T12:00:00-05:00[America/New_York]'
╭───┬────╮
│ 0 │ 53 │
│ 1 │  1 │
╰───┴────╯

> dt part offset '2025-03-15T10:23:00+05:30[Asia/Kolkata]'
19800

> dt part epoch '2025-03-15T14:23:00Z'
1742048580

> [[event at]; [deploy '2025-03-14T10:23:00-04:00']] | dt part hour --columns [at]
╭───┬────────┬────╮
│ # │ event  │ at │
├───┼────────┼────┤
│ 0 │ deploy │ 10 │
╰───┴────────┴────╯
```
