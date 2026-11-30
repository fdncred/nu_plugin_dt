# Input

This page covers how dt commands read datetimes, durations and time zones, and what they give
back. The examples assume `$env.TZ = 'America/New_York'`. When Nushell displays a single date it
also shows how long ago it was, as in `(2 years ago)`; the examples in these docs leave that off.

## Arguments or the pipeline

Most commands read their values from the arguments. When there are no arguments, they read
from the pipeline. Arguments win when both are present.

```nushell
> dt format -f '%F' '2025-06-01T00:00:00Z'
2025-06-01

> ['2025-01-01T00:00:00Z' '2025-06-01T00:00:00Z'] | dt format -f '%F'
╭───┬────────────╮
│ 0 │ 2025-01-01 │
│ 1 │ 2025-06-01 │
╰───┴────────────╯
```

One value in gives one value out. Several arguments or a list give a list, even when the list
holds one item.

Lists and external command output are processed one item at a time and come back as a stream,
so a command later in the pipeline can stop early. `dt seq daily` never ends on its own, but
`dt seq daily | first 3` finishes at once.

## Datetime forms

dt reads a datetime with one of three parsers. Values you type as arguments or flags get the
flexible parser. Values in the pipeline get the piped parser, which refuses relative forms
because reading a column of `1d` values as "one day from now" would quietly give wrong results.
A few arguments that must name an exact instant, such as the argument of `dt tz-compatible`,
get the strict parser.

| Form | Example | Argument | Pipeline | Strict |
| --- | --- | --- | --- | --- |
| RFC 9557 | `2025-03-15T10:23:00-04:00[America/New_York]` | yes | yes | yes |
| RFC 3339 | `2025-03-15T10:23:00-04:00` | yes | yes | yes |
| RFC 2822 | `Sat, 15 Mar 2025 10:23:00 -0400` | yes | yes | yes |
| Nushell `date` value | `2025-03-15T10:23:00-04:00` unquoted, or `date now` | yes | yes | yes |
| Civil date | `2025-03-15` | yes | yes | no |
| Civil datetime | `2025-03-15T08:30`, `1976-11-18T12:34:56.987654321` | yes | yes | no |
| US month-first date | `07/09/24`, `7/9/2024` | yes | yes | no |
| Keyword | `now`, `today`, `yesterday`, `tomorrow` | yes | no | no |
| Duration from now | `1d`, `'-1d'`, `1 day ago`, `1y1s`, a Nushell `duration` | yes | no | no |
| Time of day | `08:30`, `5pm`, `5pm tomorrow`, `5pm 1 week` | yes | no | no |
| Weekday | `thurs`, `this thurs`, `last FRIDAY`, `next saturday`, `5pm next wed` | yes | no | no |

Details:

- Civil dates and datetimes, which have no offset, are placed in the system time zone. A date
  with no time is the first instant of that day.
- US month-first dates are always read month first. A first number above 12 is an error rather
  than a day, so every date in a column is read the same way.
- An RFC 3339 datetime keeps its fixed offset. A `Z` or `-00:00` offset means the local offset
  is unknown, which Jiff calls the `Etc/Unknown` time zone.
- RFC 2822 accepts the old zone names such as `EST`, which become fixed offsets.
- Keywords give the first instant of the day, except `now`.
- A Nushell `duration` given as a datetime, such as `(-1day)`, is added to the current time.

```nushell
> '2025-03-15T08:30' | dt format -f rfc9557
2025-03-15T08:30:00-04:00[America/New_York]

> dt format -f rfc9557 'Wed, 10 Jan 2024 05:34:45 EST'
2024-01-10T05:34:45-05:00[-05:00]

> dt format -f rfc3339 '2025-03-15T10:23:00Z'
2025-03-15T10:23:00Z
```

Forms that none of the parsers accept include ISO dates without zero padding such as
`2024-7-9`, and month names such as `Apr 1, 2022 20:46:15`. Parse those with a strptime format:

```nushell
> dt parse -f '%b %d, %Y %H:%M:%S' 'Apr 1, 2022 20:46:15' | dt format -z system
2022-04-01T20:46:15-04:00[America/New_York]
```

## The system time zone

The system time zone is `$env.TZ` when it is set, otherwise the operating system's. dt reads
`$env.TZ` on every call, so changing it in Nushell takes effect at once.

```nushell
> with-env {TZ: Asia/Tokyo} { dt format -f rfc9557 '2025-03-15' }
2025-03-15T00:00:00+09:00[Asia/Tokyo]
```

The time zone name `system` means this zone wherever dt takes a time zone, as in
`dt in system` or `dt format -z system`.

## Quoting

Quote these when you pass them as arguments:

- Anything that starts with `-`, such as `'-1d'` or `'-05:00'`. Unquoted, Nushell reads it as a
  flag.
- Dates and datetimes, such as `'2025-03-15'`. Unquoted, Nushell parses them itself into `date`
  values. Those carry only a fixed offset, and UTC when none is written, so the system time zone
  and its daylight saving time rules are lost.
- Durations whose calendar units matter, such as `'1wk'` or `'2h30m'`. Unquoted, Nushell reads
  some of them as its own `duration` values, which are an exact number of nanoseconds, so `1wk`
  becomes 168 hours.

```nushell
> '2025-03-15' | dt format -f rfc9557
2025-03-15T00:00:00-04:00[America/New_York]

> 2025-03-15 | dt format -f rfc9557
2025-03-15T00:00:00+00:00[UTC]
```

## Durations

Durations are covered in [durations.md](durations.md#duration-forms).

## Time zones

Time zones may be IANA names such as `America/New_York`, fixed offsets such as `-05:00`, POSIX
TZ rules such as `EST5EDT,M3.2.0,M11.1.0`, or `system`. See
[time-zones.md](time-zones.md#time-zone-forms).

## What comes back

Datetimes come back as Nushell `date` values. A Nushell date keeps the instant and its UTC offset
but not the time zone name, so `America/New_York` becomes `-04:00` or `-05:00`. To keep the name
in text, format while dt still knows it:

- `dt format -z <zone>` converts to a zone and then formats, so `%Z`, `%Q` and `rfc9557` show it.
- `dt in <zone> -f <format>` converts and formats in one step.

Durations come back as Nushell `duration` values when they only have hours and smaller units, and
as text in Jiff's friendly format when they have years, months, weeks or days. See
[durations.md](durations.md#what-comes-back).

## Tables and records

Commands that convert values take `--columns`, a list of cell paths. With it, a piped record or
table has those cells converted in place and every other cell left alone.

```nushell
> [[name modified]; [a.txt 2025-03-15T10:23:00-04:00]] | dt in UTC --columns [modified] | dt format -f rfc3339 --columns [modified]
╭───┬───────┬───────────────────────────╮
│ # │ name  │         modified          │
├───┼───────┼───────────────────────────┤
│ 0 │ a.txt │ 2025-03-15T14:23:00+00:00 │
╰───┴───────┴───────────────────────────╯
```

`dt compare` and `dt sort` with `--columns` keep the rows unchanged and filter or reorder them by
those cells.

## Tagged data

A record shaped like `{tags: [{value, range}], data}` is tagged data. Commands that take
datetimes or durations work on its tags and keep the data. See [tagged-data.md](tagged-data.md).
