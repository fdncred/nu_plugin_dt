# Recurrence

`dt seq` generates datetimes from a recurrence rule, the `RRULE` of
[RFC 5545](https://icalendar.org/iCalendar-RFC-5545/3-8-5-3-recurrence-rule.html) that calendar
programs use for repeating events. The examples assume `$env.TZ = 'America/New_York'` and format
the results so each one shows its weekday and time zone.

## `dt seq`

```nushell
> dt seq {flags} <frequency> (datetime)
```

`frequency` is how often the sequence repeats: `yearly`, `monthly`, `weekly`, `daily`, `hourly`,
`minutely` or `secondly`. Abbreviations such as `mo`, `d` or `h` work too. `datetime` is the
first datetime of the sequence and defaults to now.

Quote the start datetime, as in `'2025-03-09T00:00'`. Unquoted, Nushell parses it as its own
`date` with a fixed offset, UTC when none is written, and the sequence loses the system time zone
and its daylight saving time rules.

Without `-c/--count` or `-u/--until` the sequence never ends. It is a stream, so
`dt seq daily | first 3` stops after three.

### Flags

| Flag | RFC 5545 | Description |
| --- | --- | --- |
| `-i, --interval <int>` | `INTERVAL` | Repeat every N frequency units; `-i 2` with `monthly` is every other month (default: 1) |
| `-c, --count <int>` | `COUNT` | Generate this many datetimes; 0 gives an empty list |
| `-u, --until <datetime>` | `UNTIL` | Stop at this datetime, inclusive; accepts forms such as `3mo` for three months from now |
| `--week-start <weekday>` | `WKST` | The weekday weeks start on (default: Monday) |
| `-m, --month <list>` | `BYMONTH` | Months, 1 to 12 or names such as `jan` |
| `--week <list>` | `BYWEEKNO` | Weeks of the year, 1 to 53, or -53 to -1 from the end; yearly only |
| `--doy <list>` | `BYYEARDAY` | Days of the year, 1 to 366, or -366 to -1 from the end; yearly, hourly, minutely or secondly only |
| `-d, --day <list>` | `BYMONTHDAY` | Days of the month, 1 to 31, or -31 to -1 from the end; not weekly |
| `-w, --week-day <list>` | `BYDAY` | Weekdays such as `fri` or `mon..wed`, or numbered ones such as `1-fri` or `-1-fri`, which are monthly or yearly only |
| `-H, --hour <list>` | `BYHOUR` | Hours, 0 to 23 |
| `-M, --minute <list>` | `BYMINUTE` | Minutes, 0 to 59 |
| `-S, --second <list>` | `BYSECOND` | Seconds, 0 to 59 |
| `--set-position <list>` | `BYSETPOS` | Keep only these positions, 1 to 366 or -366 to -1, of the datetimes generated in each interval; needs another list flag |

`-c/--count` and `-u/--until` can't be used together.

### List flags

A list flag takes one value, a range, or a comma separated mix of both: `5`, `5..7`, `mon..fri`,
`2,5..7,12`. Ranges are inclusive. A list flag may also be repeated, as in `-m 2 -m 5`, and the
values add up. A repeated flag that is not a list keeps its last value.

A list either adds datetimes or filters them, depending on the frequency. `--day 1,15` at
`monthly` frequency makes two datetimes in each month. At `daily` frequency it keeps only the
days that fall on the 1st or 15th.

### Dates that don't exist

Dates that don't exist, such as February 30, are skipped rather than moved:

```nushell
> dt seq monthly '2025-01-31' -c 4 | dt format -f '%F'
╭───┬────────────╮
│ 0 │ 2025-01-31 │
│ 1 │ 2025-03-31 │
│ 2 │ 2025-05-31 │
│ 3 │ 2025-07-31 │
╰───┴────────────╯
```

Local times in a daylight saving time gap are skipped too, and a local time that happens twice is
emitted at both offsets.

## Examples

```nushell
# The next five Friday the 13ths
> dt seq monthly '2025-04-15T12:00' --week-day fri --day 13 --count 5 | dt format -z system -f '%a %F %T %:z %Q'
╭───┬─────────────────────────────────────────────────╮
│ 0 │ Fri 2025-06-13 12:00:00 -04:00 America/New_York │
│ 1 │ Fri 2026-02-13 12:00:00 -05:00 America/New_York │
│ 2 │ Fri 2026-03-13 12:00:00 -04:00 America/New_York │
│ 3 │ Fri 2026-11-13 12:00:00 -05:00 America/New_York │
│ 4 │ Fri 2027-08-13 12:00:00 -04:00 America/New_York │
╰───┴─────────────────────────────────────────────────╯

# Monday, Wednesday and Friday at 8:30 until May
> dt seq daily '2025-04-18' -w mon,wed,fri -H 8 -M 30 --until '2025-05-01' | dt format -z system -f '%a %F %T %:z %Q'
╭───┬─────────────────────────────────────────────────╮
│ 0 │ Fri 2025-04-18 08:30:00 -04:00 America/New_York │
│ 1 │ Mon 2025-04-21 08:30:00 -04:00 America/New_York │
│ 2 │ Wed 2025-04-23 08:30:00 -04:00 America/New_York │
│ 3 │ Fri 2025-04-25 08:30:00 -04:00 America/New_York │
│ 4 │ Mon 2025-04-28 08:30:00 -04:00 America/New_York │
│ 5 │ Wed 2025-04-30 08:30:00 -04:00 America/New_York │
╰───┴─────────────────────────────────────────────────╯

# The last workday of each month
> dt seq monthly '2025-04-15T12:00' -w mon..fri --set-position -1 -c 3 | dt format -z system -f '%a %F %T %:z %Q'
╭───┬─────────────────────────────────────────────────╮
│ 0 │ Wed 2025-04-30 12:00:00 -04:00 America/New_York │
│ 1 │ Fri 2025-05-30 12:00:00 -04:00 America/New_York │
│ 2 │ Mon 2025-06-30 12:00:00 -04:00 America/New_York │
╰───┴─────────────────────────────────────────────────╯

# The last Saturday of every other month
> dt seq monthly '2025-04-15T12:00' --interval 2 -w -1-sat -c 4 | dt format -z system -f '%a %F %T %:z %Q'
╭───┬─────────────────────────────────────────────────╮
│ 0 │ Sat 2025-04-26 12:00:00 -04:00 America/New_York │
│ 1 │ Sat 2025-06-28 12:00:00 -04:00 America/New_York │
│ 2 │ Sat 2025-08-30 12:00:00 -04:00 America/New_York │
│ 3 │ Sat 2025-10-25 12:00:00 -04:00 America/New_York │
╰───┴─────────────────────────────────────────────────╯

# The first and last day of each month in the first quarter
> dt seq yearly '2025-01-01' -m jan..mar -d 1,-1 -c 4 | dt format -z system -f '%a %F %T %:z %Q'
╭───┬─────────────────────────────────────────────────╮
│ 0 │ Wed 2025-01-01 00:00:00 -05:00 America/New_York │
│ 1 │ Fri 2025-01-31 00:00:00 -05:00 America/New_York │
│ 2 │ Sat 2025-02-01 00:00:00 -05:00 America/New_York │
│ 3 │ Fri 2025-02-28 00:00:00 -05:00 America/New_York │
╰───┴─────────────────────────────────────────────────╯

# A leap day, which skips years without one
> dt seq yearly '2024-02-29' -c 3 | dt format -z system -f '%a %F %T %:z %Q'
╭───┬─────────────────────────────────────────────────╮
│ 0 │ Thu 2024-02-29 00:00:00 -05:00 America/New_York │
│ 1 │ Tue 2028-02-29 00:00:00 -05:00 America/New_York │
│ 2 │ Sun 2032-02-29 00:00:00 -05:00 America/New_York │
╰───┴─────────────────────────────────────────────────╯

# Every hour, skipping the one daylight saving time removes
> dt seq hourly '2025-03-09T00:00' -c 4 | dt format -z system -f '%a %F %T %:z %Q'
╭───┬─────────────────────────────────────────────────╮
│ 0 │ Sun 2025-03-09 00:00:00 -05:00 America/New_York │
│ 1 │ Sun 2025-03-09 01:00:00 -05:00 America/New_York │
│ 2 │ Sun 2025-03-09 03:00:00 -04:00 America/New_York │
│ 3 │ Sun 2025-03-09 04:00:00 -04:00 America/New_York │
╰───┴─────────────────────────────────────────────────╯

# The next US Thanksgiving, the fourth Thursday of November
> (dt seq yearly '2025-01-01' -m nov -w 4-thu -c 1).0
Thu, 27 Nov 2025 00:00:00 -0500

# The first three days of a sequence starting now
> dt seq daily | first 3
```
