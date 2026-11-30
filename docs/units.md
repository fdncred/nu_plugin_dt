# Units and rounding

The unit names dt accepts, and how its rounding modes behave.

## Calendar and time units

`-s/--smallest`, `-l/--largest`, `-a/--as` and `-b/--biggest` take one of these units. Names are
case-insensitive.

| Unit | Also written |
| --- | --- |
| `year` | `years`, `yrs`, `yr`, `y` |
| `month` | `months`, `mos`, `mo` |
| `week` | `weeks`, `wks`, `wk`, `w` |
| `day` | `days`, `d` |
| `hour` | `hours`, `hrs`, `hr`, `h` |
| `minute` | `minutes`, `mins`, `min`, `m` |
| `second` | `seconds`, `secs`, `sec`, `s` |
| `millisecond` | `milliseconds`, `millis`, `milli`, `msecs`, `msec`, `ms` |
| `microsecond` | `microseconds`, `micros`, `micro`, `usecs`, `µsecs`, `usec`, `µsec`, `us`, `µs` |
| `nanosecond` | `nanoseconds`, `nanos`, `nano`, `nsecs`, `nsec`, `ns` |

Years, months, weeks and days are calendar units, whose length depends on the date and time zone.
The rest are time units with a fixed length. See [durations.md](durations.md#calendar-units-need-a-datetime).

## Snap units

`dt snap`, `dt start-of` and `dt end-of` take `year`, `month`, `week-sunday`, `week-monday`,
`day`, `hour`, `minute`, `second`, `millisecond` or `microsecond`. The other spellings of those
units in the table above work too, and the weeks may be written `wk-sunday`, `w-sunday`,
`wk-monday` or `w-monday`.

## `dt part` units

`dt part` has its own list, with SQL `DATEPART` names among the aliases. `m` and `w` are refused
because SQL reads them as month and weekday while the rest of dt reads them as minute and week.
`dt part --list` prints this table for the current time.

The values below are for `2025-03-15T10:23:00.123456789-04:00[America/New_York]`.

| Unit | Also written | Example | Description |
| --- | --- | --- | --- |
| `year` | `years`, `yrs`, `yr`, `y`, `yyyy`, `yy` | 2025 | Calendar year |
| `iso-year` | `isoyear`, `iso-yr`, `week-year` | 2025 | ISO 8601 week-numbering year, which differs from the calendar year for some days around January 1 |
| `quarter` | `quarters`, `qtrs`, `qtr`, `qs`, `qq`, `q` | 1 | Quarter of the year, 1 to 4 |
| `month` | `months`, `mos`, `mo`, `mths`, `mth`, `mon`, `mm` | 3 | Month of the year, 1 to 12 |
| `week` | `weeks`, `wks`, `wk`, `ww`, `iso-week`, `iso_week`, `isoweek`, `isowk`, `isoww` | 11 | ISO 8601 week of the ISO year, 1 to 53, with weeks starting on Monday |
| `week-sunday` | `wk-sunday`, `w-sunday` | 10 | Week of the year, 0 to 53, where week 1 starts on the first Sunday, as strftime `%U` |
| `week-monday` | `wk-monday`, `w-monday` | 10 | Week of the year, 0 to 53, where week 1 starts on the first Monday, as strftime `%W` |
| `day` | `days`, `dd`, `d`, `day-of-month`, `dom` | 15 | Day of the month, 1 to 31 |
| `day-of-year` | `dayofyear`, `doy`, `dy`, `yday` | 74 | Day of the year, 1 to 366 |
| `weekday` | `day-of-week`, `dayofweek`, `dow`, `dw`, `wday`, `wds`, `wd` | 6 | Day of the week, Sunday = 0 to Saturday = 6 |
| `iso-weekday` | `isoweekday`, `iso-dow`, `isodow` | 6 | ISO 8601 day of the week, Monday = 1 to Sunday = 7 |
| `days-in-month` | | 31 | Number of days in the month, 28 to 31 |
| `days-in-year` | | 365 | Number of days in the year, 365 or 366 |
| `hour` | `hours`, `hrs`, `hr`, `h`, `hh` | 10 | Hour of the day, 0 to 23 |
| `minute` | `minutes`, `mins`, `min`, `mi`, `n` | 23 | Minute of the hour, 0 to 59 |
| `second` | `seconds`, `secs`, `sec`, `s`, `ss` | 0 | Second of the minute, 0 to 59 |
| `millisecond` | `milliseconds`, `millis`, `milli`, `msecs`, `msec`, `ms` | 123 | Millisecond digits of the second, 0 to 999 |
| `microsecond` | `microseconds`, `micros`, `micro`, `usecs`, `µsecs`, `usec`, `µsec`, `us`, `µs`, `mcs` | 456 | Microsecond digits after the milliseconds, 0 to 999 |
| `nanosecond` | `nanoseconds`, `nanos`, `nano`, `nsecs`, `nsec`, `ns` | 789 | Nanosecond digits after the microseconds, 0 to 999 |
| `subsec-nanosecond` | `subsec-nanos`, `subsec` | 123456789 | The whole fraction of the second in nanoseconds, 0 to 999999999 |
| `offset` | `utc-offset`, `tzoffset`, `tz` | -14400 | UTC offset in seconds, positive east of UTC |
| `epoch` | `epoch-seconds`, `epoch-secs`, `unix`, `timestamp` | 1742048580 | Seconds since 1970-01-01T00:00:00Z |
| `epoch-millis` | `epoch-milliseconds`, `epoch-ms` | 1742048580123 | Milliseconds since 1970-01-01T00:00:00Z |
| `epoch-micros` | `epoch-microseconds`, `epoch-us` | 1742048580123456 | Microseconds since 1970-01-01T00:00:00Z |
| `epoch-nanos` | `epoch-nanoseconds`, `epoch-ns` | 1742048580123456789 | Nanoseconds since 1970-01-01T00:00:00Z, only for years 1677 to 2262 |

`millisecond`, `microsecond` and `nanosecond` are the three-digit groups of the fraction, as in
Nushell's `into record`. `subsec-nanosecond` is the whole fraction.

## Rounding modes

`-m/--mode` sets how `dt round`, `dt duration-round` and `dt diff` round to the smallest unit.
The default is `half-expand`, which rounds a tie away from zero, as taught in school.

| Mode | Rounds |
| --- | --- |
| `ceil` | Up, toward positive infinity |
| `floor` | Down, toward negative infinity |
| `expand` | Away from zero |
| `trunc` | Toward zero |
| `half-ceil` | To the nearest; a tie goes up |
| `half-floor` | To the nearest; a tie goes down |
| `half-expand` | To the nearest; a tie goes away from zero |
| `half-trunc` | To the nearest; a tie goes toward zero |
| `half-even` | To the nearest; a tie goes to the even value |

Each mode rounding these durations to whole hours, with `dt duration-round <duration> -s hour -l hour -m <mode>`:

| Mode | `2h20m` | `2h30m` | `3h30m` | `'-2h30m'` |
| --- | --- | --- | --- | --- |
| `ceil` | 3h | 3h | 4h | 2h ago |
| `floor` | 2h | 2h | 3h | 3h ago |
| `expand` | 3h | 3h | 4h | 3h ago |
| `trunc` | 2h | 2h | 3h | 2h ago |
| `half-ceil` | 2h | 3h | 4h | 2h ago |
| `half-floor` | 2h | 2h | 3h | 3h ago |
| `half-expand` | 2h | 3h | 4h | 3h ago |
| `half-trunc` | 2h | 2h | 3h | 2h ago |
| `half-even` | 2h | 2h | 4h | 2h ago |

## Increments

`-i/--increment` rounds to a multiple of the smallest unit, as in `-s minute -i 15` for quarter
hours. When rounding datetimes, the increment must divide the next larger unit evenly: 15
minutes works because it divides 60, and 7 minutes is an error.

`dt round` with `-s month` counts months from January 1st, so `-i 3` rounds to quarters:

```nushell
> dt round -s month -i 3 -m floor '2025-05-15T00:00Z' | dt format -f rfc3339
2025-04-01T00:00:00+00:00
```
