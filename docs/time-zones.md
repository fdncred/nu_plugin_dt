# Time zones

Commands that convert datetimes between time zones and inspect a zone's history of offset
changes. The examples assume `$env.TZ = 'America/New_York'`.

## Time zone forms

Wherever a dt command takes a time zone, it accepts:

| Form | Examples |
| --- | --- |
| An IANA time zone name | `America/New_York`, `Asia/Kolkata`, `UTC` |
| A fixed offset | `'-05:00'`, `+1100` |
| A POSIX TZ rule | `EST5EDT,M3.2.0,M11.1.0` |
| The system time zone | `system`, which is `$env.TZ` when set, otherwise the operating system's |

Quote an offset that starts with `-`, or Nushell reads it as a flag. `dt tz-list` prints every
IANA name.

## Names and offsets

A time zone such as `America/New_York` is a set of rules: `-05:00` in winter, `-04:00` in summer,
and the dates it switches. A Nushell `date` keeps only the instant and one offset, so a datetime
that passes through a Nushell date loses its zone name, and later arithmetic on it uses that fixed
offset.

dt keeps the name for as long as it can. To get text that names the zone, format while dt still
knows it:

```nushell
> dt in Asia/Kolkata '2025-03-29T16:33:00Z' -f rfc9557
2025-03-29T22:03:00+05:30[Asia/Kolkata]

> dt now | dt format -z system -f '%H:%M %Z'
```

## Daylight saving time

Most zones skip an hour when daylight saving time starts, and repeat one when it ends.

A civil datetime in the skipped hour moves forward by the length of the gap. A civil datetime in
the repeated hour takes the earlier of its two offsets.

```nushell
> '2025-03-09T02:30' | dt format -f rfc9557
2025-03-09T03:30:00-04:00[America/New_York]

> '2025-11-02T01:30' | dt format -f rfc9557
2025-11-02T01:30:00-04:00[America/New_York]
```

Commands that work in calendar units use the zone's real day lengths. `dt add 1d` keeps the
wall clock time, `dt round -s day` knows a day can be 23 or 25 hours long, and `dt seq` skips
local times that don't exist and emits repeated ones at both offsets.

## `dt in`

Convert datetimes into a time zone, or one datetime into several time zones.

```nushell
> dt in {flags} <datetime-or-time-zone> ...(values)
```

| Flag | Description |
| --- | --- |
| `-f, --format <format>` | Format each converted datetime as text, like `dt format -f`, while its zone name is still known |
| `--columns <cell-paths>` | Convert these columns of a piped table in place |

The first argument decides the shape. A time zone first converts every datetime after it, or the
piped datetimes. A datetime first converts it into every time zone after it.

```nushell
> dt in Pacific/Honolulu '2025-03-29T12:33:00-04:00[America/New_York]'
Sat, 29 Mar 2025 06:33:00 -1000

> dt in '2025-03-29T12:33:00-04:00[America/New_York]' Pacific/Honolulu Israel Asia/Kolkata -f rfc9557
╭───┬─────────────────────────────────────────────╮
│ 0 │ 2025-03-29T06:33:00-10:00[Pacific/Honolulu] │
│ 1 │ 2025-03-29T19:33:00+03:00[Israel]           │
│ 2 │ 2025-03-29T22:03:00+05:30[Asia/Kolkata]     │
╰───┴─────────────────────────────────────────────╯

> ['2025-03-29T16:33:00Z' '2025-12-01T00:00:00Z'] | dt in America/New_York -f rfc9557
╭───┬─────────────────────────────────────────────╮
│ 0 │ 2025-03-29T12:33:00-04:00[America/New_York] │
│ 1 │ 2025-11-30T19:00:00-05:00[America/New_York] │
╰───┴─────────────────────────────────────────────╯

> dt in '-05:00' '2025-03-29T12:33:00-04:00[America/New_York]'
Sat, 29 Mar 2025 11:33:00 -0500

> dt in '2025-03-29T12:33:00-04:00[America/New_York]' Asia/Kolkata Europe/London -f '%H:%M %Z'
╭───┬───────────╮
│ 0 │ 22:03 IST │
│ 1 │ 16:33 GMT │
╰───┴───────────╯

> [[task due]; [ship '2025-03-15T14:23:00Z'] [demo '2025-07-01T09:00:00Z']] | dt in Asia/Tokyo --columns [due] -f rfc9557
╭───┬──────┬───────────────────────────────────────╮
│ # │ task │                  due                  │
├───┼──────┼───────────────────────────────────────┤
│ 0 │ ship │ 2025-03-15T23:23:00+09:00[Asia/Tokyo] │
│ 1 │ demo │ 2025-07-01T18:00:00+09:00[Asia/Tokyo] │
╰───┴──────┴───────────────────────────────────────╯
```

## `dt tz-list`

List every available time zone as an IANA name.

```nushell
> dt tz-list {flags}
```

| Flag | Description |
| --- | --- |
| `-d, --detailed` | Give a table with each zone's current `offset`, `abbreviation` and `dst` status |

Some system databases carry `posix/` and `right/` copies of every zone. The list leaves them out,
but they still work by name.

```nushell
> 'America/New_York' in (dt tz-list)
true

> dt tz-list | where $it starts-with 'Australia/'

> dt tz-list --detailed | where dst
```

## `dt tz-compatible`

List the time zones that use a datetime's offset at that instant.

```nushell
> dt tz-compatible <datetime>
```

The datetime must name an exact instant: RFC 9557, RFC 3339 or RFC 2822. A datetime that names
its zone is only compatible with that zone, and a `Z` offset means the local offset is unknown.

```nushell
> dt tz-compatible '2025-03-09T17:00+10:30'
╭───┬───────────────────────╮
│ 0 │ Australia/Adelaide    │
│ 1 │ Australia/Broken_Hill │
│ 2 │ Australia/South       │
│ 3 │ Australia/Yancowinna  │
╰───┴───────────────────────╯

> dt tz-compatible '2025-07-01T12:00:00+05:45'
╭───┬────────────────╮
│ 0 │ Asia/Kathmandu │
│ 1 │ Asia/Katmandu  │
╰───┴────────────────╯

> dt tz-compatible '2025-03-09T16:15:00Z'
╭───┬─────────────╮
│ 0 │ Etc/Unknown │
╰───┴─────────────╯
```

## `dt tz-next`

Find the next time a zone's offset changes after each datetime.

```nushell
> dt tz-next {flags} <time-zone> ...(datetimes)
```

| Flag | Description |
| --- | --- |
| `-i, --inclusive` | Include a transition at exactly the given datetime |
| `-c, --count <int>` | Return the nth transition after the datetime (default: 1) |
| `-d, --detailed` | Give a record with the `datetime`, the `offset`, `abbreviation` and `dst` status it switches to, and the `previous_offset` and `previous_abbreviation` |
| `--columns <cell-paths>` | Convert these columns of a piped table in place |

```nushell
> dt tz-next America/New_York '2025-03-09T03:00-04'
Sun, 2 Nov 2025 01:00:00 -0500

> dt tz-next -i America/New_York '2025-03-09T03:00-04'
Sun, 9 Mar 2025 03:00:00 -0400

> dt tz-next -c 2 America/New_York '2025-03-09T03:00-04'
Sun, 8 Mar 2026 03:00:00 -0400

> dt tz-next --detailed America/New_York '2025-03-09T03:00-04' | dt format -z America/New_York --columns [datetime]
╭───────────────────────┬─────────────────────────────────────────────╮
│ datetime              │ 2025-11-02T01:00:00-05:00[America/New_York] │
│ offset                │ -05:00                                      │
│ abbreviation          │ EST                                         │
│ dst                   │ false                                       │
│ previous_offset       │ -04:00                                      │
│ previous_abbreviation │ EDT                                         │
╰───────────────────────┴─────────────────────────────────────────────╯

> dt tz-next America/New_York now
```

## `dt tz-prev`

Find the previous time a zone's offset changed before each datetime. It takes the same flags as
`dt tz-next`.

```nushell
> dt tz-prev {flags} <time-zone> ...(datetimes)
```

```nushell
> dt tz-prev America/New_York '2025-03-09T03:00-04'
Sun, 3 Nov 2024 01:00:00 -0500

> dt tz-prev -d Europe/Berlin '2025-06-01T00:00Z' | dt format -z Europe/Berlin --columns [datetime]
╭───────────────────────┬──────────────────────────────────────────╮
│ datetime              │ 2025-03-30T03:00:00+02:00[Europe/Berlin] │
│ offset                │ +02:00                                   │
│ abbreviation          │ CEST                                     │
│ dst                   │ true                                     │
│ previous_offset       │ +01:00                                   │
│ previous_abbreviation │ CET                                      │
╰───────────────────────┴──────────────────────────────────────────╯
```

## `dt tz-seq`

List a zone's transitions after a datetime, or before it with `--past`.

```nushell
> dt tz-seq {flags} <time-zone>
```

| Flag | Description |
| --- | --- |
| `-r, --relative <datetime>` | List transitions relative to this datetime (default: now) |
| `-i, --inclusive` | Include a transition at exactly the relative datetime |
| `-c, --count <int>` | Show only this many transitions; may be zero |
| `-p, --past` | List transitions before the relative datetime, latest first |
| `-d, --detailed` | Give a record per transition, as `dt tz-next --detailed` does |

```nushell
> dt tz-seq -c 5 Australia/Sydney -r '2025-06-01T00:00:00Z' | dt format -z Australia/Sydney
╭───┬─────────────────────────────────────────────╮
│ 0 │ 2025-10-05T03:00:00+11:00[Australia/Sydney] │
│ 1 │ 2026-04-05T02:00:00+10:00[Australia/Sydney] │
│ 2 │ 2026-10-04T03:00:00+11:00[Australia/Sydney] │
│ 3 │ 2027-04-04T02:00:00+10:00[Australia/Sydney] │
│ 4 │ 2027-10-03T03:00:00+11:00[Australia/Sydney] │
╰───┴─────────────────────────────────────────────╯

> dt tz-seq America/New_York --past -c 2 -r '2025-06-01T00:00:00Z' | dt format -z America/New_York
╭───┬─────────────────────────────────────────────╮
│ 0 │ 2025-03-09T03:00:00-04:00[America/New_York] │
│ 1 │ 2024-11-03T01:00:00-05:00[America/New_York] │
╰───┴─────────────────────────────────────────────╯

# Zones without daylight saving time have no future transitions
> dt tz-seq Asia/Kolkata -r '2025-06-01T00:00:00Z'
╭────────────╮
│ empty list │
╰────────────╯
```

## `dt tz`

Print the commands in this group as a table of names and descriptions.

```nushell
> dt tz
```
