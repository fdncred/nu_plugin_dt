# Tagged data

The tag commands find datetimes, or other patterns, in data and attach them to it. Other dt
commands then convert, filter or sort the tags while the data rides along, and `dt untag` turns
the result back into data. The examples assume `$env.TZ = 'America/New_York'`.

```nushell
> 'deployed at 2025-03-15T14:23:00Z' | dt tag-lines | dt in Asia/Kolkata | dt untag --substitute
deployed at 2025-03-15T19:53:00+05:30
```

These commands are a port of bttf's `tag` commands and `untag`. Where bttf writes JSON lines,
dt uses Nushell records, and `dt untag` reads bttf's JSON lines too.

## The record shape

Tagged data is a record with a `tags` list and the `data` the tags came from:

```nushell
{tags: [{value: '2025-03-15T14:23:00Z', range: [3, 23]}], data: 'at 2025-03-15T14:23:00Z'}
```

- `value` is the tag: a datetime as text, or after conversion a Nushell `date`, duration or
  other value.
- `range` is the byte range of the tag within `data`, start inclusive and end exclusive. It is
  present when the tag was found in the data, and `dt untag --substitute` uses it.
- `data` is a line, a file path, or any other string.

You can build these records yourself; `tags` may be missing and `range` is optional.

## Commands that read tagged data

Every dt command that takes datetimes or durations from the pipeline, such as `dt in`,
`dt format`, `dt add`, `dt round`, `dt part`, `dt since` or `dt duration-format`, also takes
tagged data. It converts each tag's `value` and keeps `range` and `data`:

```nushell
> {tags: [{value: '2025-03-29T16:33:00Z'}], data: 'deploy finished'} | dt in Asia/Kolkata -f rfc9557
╭──────┬─────────────────────────────────────────────────╮
│      │ ╭───┬─────────────────────────────────────────╮ │
│ tags │ │ # │                  value                  │ │
│      │ ├───┼─────────────────────────────────────────┤ │
│      │ │ 0 │ 2025-03-29T22:03:00+05:30[Asia/Kolkata] │ │
│      │ ╰───┴─────────────────────────────────────────╯ │
│ data │ deploy finished                                 │
╰──────┴─────────────────────────────────────────────────╯
```

### Filtering and sorting

`dt compare` removes the tags that fail its inequality and keeps a record while at least one
tag is left. With `--all`, it keeps a record only when every tag passes. The default can give
false positives, a record with one recent and one old tag, but never false negatives.

```nushell
> {tags: [{value: '2025-03-10T09:00:00Z'} {value: '2025-03-12T09:00:00Z'}], data: 'log line'} | dt compare lt '2025-03-11T00:00:00Z' | dt format -f rfc3339
╭──────┬───────────────────────────────────╮
│      │ ╭───┬───────────────────────────╮ │
│ tags │ │ # │           value           │ │
│      │ ├───┼───────────────────────────┤ │
│      │ │ 0 │ 2025-03-10T09:00:00+00:00 │ │
│      │ ╰───┴───────────────────────────╯ │
│ data │ log line                          │
╰──────┴───────────────────────────────────╯
```

`dt sort` orders records by their tags:

```nushell
> ([{tags: [{value: '2025-03-02T00:00:00Z'}], data: 'b.txt'} {tags: [{value: '2025-03-01T00:00:00Z'}], data: 'a.txt'}] | dt sort).data
╭───┬───────╮
│ 0 │ a.txt │
│ 1 │ b.txt │
╰───┴───────╯
```

## Inputs and outputs

The tag commands read file paths or lines from the pipeline. A string or byte stream, such as the
output of `^git ls-files` or `open --raw access.log`, is split into lines. A list gives one item
per element, either a string or an `ls`-style record whose `name` column is used. `dt tag-files`
and `dt tag-stat` also take paths as arguments, and `dt tag-lines` takes one file to read.

One input gives one record. Anything else gives a list, streamed lazily, so `| first 10` stops
reading early. Relative paths are resolved against Nushell's current directory, and `data` keeps
each path as it was given.

`dt tag-files`, `dt tag-exec` and `dt tag-stat` work on `-j/--threads` threads, the number of
CPUs by default. The output keeps the input order.

## `dt tag-lines`

Tag each line with the datetimes found in it, or with matches of your own patterns.

```nushell
> dt tag-lines {flags} (path)
```

| Flag | Description |
| --- | --- |
| `-e, --regex <pattern>` | A pattern, or list of patterns, to extract; a capture group named `tag` selects the tag within each match; repeatable |
| `--regexp <pattern>` | Another name for `--regex` |
| `--auto <kind>` | Built-in patterns: `datetime` (the default without `--regex`), `timezone`, or `none` (the default with `--regex`) |
| `--all` | Tag every match instead of only the first one in each line |

The built-in datetime patterns find RFC 9557, RFC 3339, RFC 2822 and RFC 9110 timestamps, and
each match is checked by parsing it, so `2025-13-45T99Z` is not tagged. `--auto timezone` finds
IANA time zone names. Your patterns and the built-in ones can be combined; yours win when two
match at the same place.

Every line becomes a record, with an empty `tags` list when nothing matched. `data` is the line
without its `\n` or `\r\n`.

```nushell
> '2025-03-15T00-04: yadda yadda yadda' | dt tag-lines
╭──────┬───────────────────────────────────────╮
│      │ ╭───┬──────────────────┬────────────╮ │
│ tags │ │ # │      value       │   range    │ │
│      │ ├───┼──────────────────┼────────────┤ │
│      │ │ 0 │ 2025-03-15T00-04 │ ╭───┬────╮ │ │
│      │ │   │                  │ │ 0 │  0 │ │ │
│      │ │   │                  │ │ 1 │ 16 │ │ │
│      │ │   │                  │ ╰───┴────╯ │ │
│      │ ╰───┴──────────────────┴────────────╯ │
│ data │ 2025-03-15T00-04: yadda yadda yadda   │
╰──────┴───────────────────────────────────────╯

> 'July 2, 1995: I did something.' | dt tag-lines -e '(?<tag>\S+ [0-9]{1,2}, [0-9]{4}):'
╭──────┬───────────────────────────────────╮
│      │ ╭───┬──────────────┬────────────╮ │
│ tags │ │ # │    value     │   range    │ │
│      │ ├───┼──────────────┼────────────┤ │
│      │ │ 0 │ July 2, 1995 │ ╭───┬────╮ │ │
│      │ │   │              │ │ 0 │  0 │ │ │
│      │ │   │              │ │ 1 │ 12 │ │ │
│      │ │   │              │ ╰───┴────╯ │ │
│      │ ╰───┴──────────────┴────────────╯ │
│ data │ July 2, 1995: I did something.    │
╰──────┴───────────────────────────────────╯

# Rewrite the timestamps of a log file in the system time zone
> dt tag-lines access.log | dt in system | dt untag --substitute

# Add a pattern of your own to the built-in datetime patterns
> open --raw access.log | dt tag-lines -e '[0-9]{2}/[A-Z][a-z]{2}/[0-9]{4}' --auto datetime
```

Use `dt parse` to turn what a custom pattern matched into datetimes.

## `dt tag-files`

Tag file paths with the datetimes, or other patterns, found in each file's contents.

```nushell
> dt tag-files {flags} ...(paths)
```

| Flag | Description |
| --- | --- |
| `-e, --regex <pattern>` | A pattern, or list of patterns, to extract, as for `dt tag-lines` |
| `--regexp <pattern>` | Another name for `--regex` |
| `--auto <kind>` | Built-in patterns: `datetime`, `timezone` or `none`, as for `dt tag-lines` |
| `--all` | Tag every match instead of only the first one in each file |
| `-j, --threads <int>` | The number of threads (default: the number of CPUs) |
| `--mmap` | Read large files through memory maps; the default except on macOS |
| `--no-mmap` | Never use memory maps |

Each file is searched as a whole, so a pattern can match across lines. A file in a list that
can't be read, such as a directory, is skipped with a message on stderr. For a single path it is
an error.

With `--mmap`, a file that is truncated while it is being searched can crash the plugin process.
Use `--no-mmap` if that is a concern. When both flags are given, the last one wins.

```nushell
> ls *.pdf | dt tag-files

> dt tag-files notes.txt journal.txt --all

> glob public/**/*.html | dt tag-files -e '<span class="post-meta">(?<tag>\S+ [0-9]{1,2}, [0-9]{4})'

> ls | where type == file | dt tag-files --auto timezone --all -j 4

# Log files ordered by their first timestamp
> ls *.log | dt tag-files | dt sort | dt untag -f '{tag} {data}'
```

## `dt tag-exec`

Run an external command for each file path and tag the path with the command's output lines.

```nushell
> dt tag-exec {flags} <command> ...(args)
```

| Flag | Description |
| --- | --- |
| `-j, --threads <int>` | The number of threads (default: the number of CPUs); give it before the command name |

`{}` in an argument is replaced with the path. Without `{}`, the path is the last argument. Write
`\{` and `\}` for literal braces.

The command runs in Nushell's current directory with Nushell's environment. A command that fails
stops the stream with its exit status and stderr.

Flags after the command name go to the command, except `-j` and `-h`, which Nushell always reads
itself. Quote them, as in `'-j'`, to pass them to the command.

```nushell
# Each file in a git repository with its last commit datetime
> ^git ls-files | dt tag-exec git log -n1 --format=%cI

# The same files, from least to most recently committed
> ^git ls-files | dt tag-exec git log -n1 --format=%cI | dt sort | dt untag -f '{tag} {data}'

# Photos with their capture time, on 4 threads
> ls *.jpg | dt tag-exec -j 4 exiftool -s3 -DateTimeOriginal '{}'

> ['notes/a.md' 'notes/b.md'] | dt tag-exec head -n1
```

## `dt tag-stat`

Tag file paths with their modified, accessed or created datetimes.

```nushell
> dt tag-stat {flags} <kinds> ...(paths)
```

| Flag | Description |
| --- | --- |
| `-j, --threads <int>` | The number of threads (default: the number of CPUs) |

`kinds` is `modified`, `accessed` or `created`, also spelled `modify`, `access`, `create`,
`creation` or `birth`. Give several as a comma separated string or a list. Whether a kind is
available depends on the platform and file system.

The datetimes are Nushell dates in UTC; use `dt in` to see them in a time zone. A list of paths
stops at the first file that can't be read.

```nushell
> dt tag-stat modified Cargo.toml

> glob **/*.rs | dt tag-stat created

> ls | dt tag-stat modified,accessed -j 2

# Files from least to most recently modified
> ls | dt tag-stat [modified] | dt sort | dt untag -f '{data}'
```

## `dt untag`

Turn tagged data back into data.

```nushell
> dt untag {flags} (path)
```

| Flag | Description |
| --- | --- |
| `-s, --substitute` | Write each tag that has a range back into the data at that range |
| `-f, --format <string>` | Output this string for each tag, with `{tag}` and `{data}` replaced |

Without flags, the output is each record's `data`. With `--substitute`, converted tags land where
the originals were. A tag that is a Nushell `date` is written as RFC 3339; run `dt format` before
`dt untag` for any other text.

With `--format`, the output is one string per tag, and records without tags give nothing.
`{data}` is substituted first when `--substitute` is also given. Escapes such as `\t` work even in
single-quoted strings, and `\{`, `\}` and `\\` are literal.

Data that is not valid UTF-8 after substitution comes back as binary. A tag range that doesn't
fit the data is an error.

```nushell
> '2024-07-19T00Z 2024-07-21T00Z' | dt tag-lines --all | dt untag
2024-07-19T00Z 2024-07-21T00Z

> '2024-07-19T00Z 2024-07-21T00Z' | dt tag-lines --all | dt in UTC | dt untag -s
2024-07-19T00:00:00+00:00 2024-07-21T00:00:00+00:00

> [{tags: [{value: '2025-03-15T00-04'}], data: 'foo'} {tags: [{value: '2025-03-15T00+11'}], data: 'bar'}] | dt untag -f '{tag}:{data}'
╭───┬──────────────────────╮
│ 0 │ 2025-03-15T00-04:foo │
│ 1 │ 2025-03-15T00+11:bar │
╰───┴──────────────────────╯

> {tags: [{value: x}], data: y} | dt untag -f '\{tag\} is {tag}'
╭───┬────────────╮
│ 0 │ {tag} is x │
╰───┴────────────╯
```

### bttf's JSON lines

`dt untag` also reads tagged data in bttf's JSON lines format, from a file given as the argument
or from strings in the pipeline:

```nushell
> dt untag tagged.jsonl -s

> '{"tags":[{"value":"2025-03-15T00-04"}],"data":{"text":"foo\n"}}' | dt untag -f '{data}\t{tag}'
╭───┬─────────────────────────╮
│ 0 │ foo    2025-03-15T00-04 │
╰───┴─────────────────────────╯
```

## `dt tag`

Print the commands in this group as a table of names and descriptions.

```nushell
> dt tag
```
