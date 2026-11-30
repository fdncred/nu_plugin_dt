# Formats

The formats `dt format`, `dt parse` and the `-f` flag of `dt in` understand. `dt to` prints all
four named formats at once.

## Named formats

| Name | Example | Description |
| --- | --- | --- |
| `rfc9557` | `2025-03-15T10:23:00-04:00[America/New_York]` | RFC 3339 plus the time zone name in brackets; the default |
| `rfc3339` | `2025-03-15T10:23:00-04:00` | RFC 3339, the ISO 8601 profile with a UTC offset |
| `rfc2822` | `Sat, 15 Mar 2025 10:23:00 -0400` | RFC 2822, as in email headers |
| `rfc9110` | `Sat, 15 Mar 2025 14:23:00 GMT` | RFC 9110, as in HTTP headers, always in GMT |

`dt parse` also takes `flexible`, which accepts every datetime form an argument accepts,
including relative ones such as `1 hour ago`. See [input.md](input.md#datetime-forms).

Any other format string that contains `%` is a strftime format.

## strftime directives

The values below are for `2025-03-15T10:23:00.123456789-04:00[America/New_York]` with
`$env.LC_ALL = 'en_US'`. `dt format --list` prints the same table for the current time, and
`dt format --list -z <zone>` for the current time in another zone.

| Directive | Example | Description |
| --- | --- | --- |
| `%%` | `%` | A literal % |
| `%A` | `Saturday` | The full weekday name |
| `%a` | `Sat` | The abbreviated weekday name |
| `%B` | `March` | The full month name |
| `%b` | `Mar` | The abbreviated month name |
| `%h` | `Mar` | The abbreviated month name, like `%b` |
| `%C` | `20` | The century of the year, not padded |
| `%c` | `Sat, Mar 15, 2025, 10:23:00 AM EDT` | The date and clock time in the locale |
| `%D` | `03/15/25` | Equivalent to `%m/%d/%y` |
| `%d` | `15` | The day of the month, zero padded |
| `%e` | `15` | The day of the month, space padded |
| `%F` | `2025-03-15` | Equivalent to `%Y-%m-%d` |
| `%f` | `123456789` | Fractional seconds, up to nanosecond precision |
| `%.f` | `.123456789` | Fractional seconds with a leading dot, up to nanosecond precision; empty when zero |
| `%N` | `123456789` | Fractional seconds in nanoseconds, like `%9f` |
| `%G` | `2025` | The ISO 8601 week-based year, zero padded to 4 digits |
| `%g` | `25` | The two-digit ISO 8601 week-based year (1969 to 2068), zero padded |
| `%H` | `10` | The hour on a 24-hour clock, zero padded |
| `%I` | `10` | The hour on a 12-hour clock, zero padded |
| `%j` | `074` | The day of the year (1 to 366), zero padded to 3 digits |
| `%k` | `10` | The hour on a 24-hour clock, space padded |
| `%l` | `10` | The hour on a 12-hour clock, space padded |
| `%M` | `23` | The minute, zero padded |
| `%m` | `03` | The month, zero padded |
| `%n` | newline | A newline |
| `%P` | `am` | am or pm |
| `%p` | `AM` | AM or PM |
| `%Q` | `America/New_York` | The IANA time zone name, or `%z` when there is none |
| `%:Q` | `America/New_York` | The IANA time zone name, or `%:z` when there is none |
| `%q` | `1` | The quarter of the year |
| `%R` | `10:23` | Equivalent to `%H:%M` |
| `%r` | `10:23:00 AM` | The 12-hour clock time in the locale |
| `%S` | `00` | The second, zero padded |
| `%s` | `1742048580` | The Unix timestamp in seconds |
| `%T` | `10:23:00` | Equivalent to `%H:%M:%S` |
| `%t` | tab | A tab |
| `%U` | `10` | The week of the year, where week 1 starts on the first Sunday, zero padded |
| `%u` | `6` | The day of the week, Monday = 1 to Sunday = 7 |
| `%V` | `11` | The ISO 8601 week of the week-based year, zero padded |
| `%W` | `10` | The week of the year, where week 1 starts on the first Monday, zero padded |
| `%w` | `6` | The day of the week, Sunday = 0 to Saturday = 6 |
| `%X` | `10:23:00 AM` | The clock time in the locale |
| `%x` | `Mar 15, 2025` | The date in the locale |
| `%Y` | `2025` | The full year, zero padded to 4 digits |
| `%y` | `25` | The two-digit year (1969 to 2068), zero padded |
| `%Z` | `EDT` | The time zone abbreviation |
| `%z` | `-0400` | The UTC offset as `+HHMM`, with seconds when needed |
| `%:z` | `-04:00` | The UTC offset as `+HH:MM`, with seconds when needed |
| `%::z` | `-04:00:00` | The UTC offset as `+HH:MM:SS` |
| `%:::z` | `-04` | The UTC offset as `+HH`, with minutes and seconds when needed |

`%Z` and `%Q` need the zone name, which a Nushell `date` doesn't keep. Pass `-z <zone>` to
`dt format` to name the zone again.

## Padding and width

A flag between `%` and the directive changes its padding or case, and a number sets its width.
The values below are for `2025-03-05T09:07:00.120-05:00[America/New_York]`:

| Directive | Result | Effect |
| --- | --- | --- |
| `%-d` | `5` | `-` removes the padding |
| `%_m` | ` 3` | `_` pads with spaces |
| `%0e` | `05` | `0` pads with zeroes |
| `%^a` | `WED` | `^` writes uppercase |
| `%#Z` | `est` | `#` swaps the case |
| `%5Y` | `02025` | A width pads to that many characters |
| `%3f` | `120` | A width on `%f` sets the number of fractional digits |

## Locales

`%c`, `%x`, `%X` and `%r` use the same locale as Nushell's `format date`: `$env.LC_ALL`, then
`$env.LC_TIME`, then `$env.LANG`, then the system locale.

```nushell
> with-env {LC_ALL: de_DE} { dt format -f '%c' '2025-03-15T10:23:00-04:00[America/New_York]' }
Sa., 15.03.2025, 10:23:00 GMT-4

> with-env {LC_ALL: fr_FR} { dt format -f '%x' '2025-03-15T10:23:00-04:00[America/New_York]' }
15 mars 2025
```

Locale formatting comes from the `locale` cargo feature, which is on by default. Without it these
four directives use Jiff's POSIX-style rendering whatever the locale. See
[installing.md](installing.md#the-locale-feature).

## Parsing

`dt parse` reads the same directives, with these differences:

- `%c`, `%r`, `%X`, `%x` and `%Z` only format. They can't be parsed.
- `%n` and `%t` match any amount of whitespace.
- When the string has no offset or time zone, the result is in the system time zone.

```nushell
> dt parse -f '%Y-%m-%d %Q' '2025-03-15 Australia/Tasmania'
Sat, 15 Mar 2025 00:00:00 +1100

> dt parse -f '%G-W%V-%u' 2025-W12-1
Mon, 17 Mar 2025 00:00:00 -0400
```
