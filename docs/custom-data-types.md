# Adding your own data types

qedact finds the common kinds of personal data out of the box. Your organization has others: a badge number, a case number, the names of sites or projects. You describe each one in the policy file. No code changes and no rebuild are needed.

A type you define works like a built-in one everywhere: it is redacted as `<YOUR_NAME>` in telemetry and gets stand-ins in prompts, it shows in findings and metrics under its name, and the policy's other settings take its name too.

## Step by step

**1. Add an entry to the policy** (`qedact.toml`). A name and one way to find it are enough:

```toml
[[detect.types]]
name = "BADGE_NUMBER"
patterns = ['\bB-\d{4}\b']
```

Write patterns in single quotes, so TOML leaves the backslashes alone.

**2. Add examples** of what must and must not be found:

```toml
must_match = ["B-1234 opened the door"]
must_not_match = ["vitamin B-12"]
```

qedact tries them each time it loads the policy, and refuses the policy if one fails. They keep a later edit from quietly breaking the type.

**3. Check it.** `qedact check` validates the policy, then shows what it finds in each line of text you give it:

```sh
$ echo 'B-1234 opened the door' | qedact check --policy qedact.toml
qedact.toml: ok
<BADGE_NUMBER> opened the door
    BADGE_NUMBER                   0.90  "B-1234"  (policy.detect.types)
```

- If the policy is refused, it says which entry is wrong and why, and exits with 1.
- `--low` also shows what scored too low to count, which tells you whether a pattern missed or its score did.
- `--types` lists the type names the policy can find by pattern or word.
- `--models DIR` runs the name models as well.

From a source checkout, build it with `bazel build //apps/qedact` and run `bazel-bin/apps/qedact/qedact check`.

**4. Put the policy in place.** A running qedact reads it again within seconds, or at once on SIGHUP. If the new policy is refused, the old one stays and the log says why.

## Worked examples

**A number with no shape of its own.** Six digits could be anything, so give the bare number a low score and name the words that make it likely. A context word near a match adds 0.35 and lifts it to at least 0.4, the score that counts by default.

```toml
[[detect.types]]
name = "EMPLOYEE_NUMBER"
patterns = ['\bEMP-\d{6}\b', { regex = '\b\d{6}\b', score = 0.1 }]
context = ["employee", "badge"]
must_match = ["EMP-004211 signed in", "employee 004211 signed in"]
must_not_match = ["took 004211 ms"]
```

**A value named by its key.** Whatever an attribute or JSON member called `employee_id` holds is an employee number:

```toml
[[detect.types]]
name = "EMPLOYEE_NUMBER"
keys = ["employee_(id|number)"]
```

**A fixed list**, such as sites or unreleased projects:

```toml
[[detect.types]]
name = "PROJECT_NAME"
words = ["Project Heron", "Bluefin"]
words_file = "projects.txt"
```

**A number with a check digit.** Most ten-digit numbers fail the check, so only real ones are found:

```toml
[[detect.types]]
name = "PROVIDER_NUMBER"
patterns = [{ regex = '\b[12]\d{9}\b', score = 0.2 }]
checksum = "npi"
context = ["npi", "provider"]
must_match = ["NPI 1234567893"]
must_not_match = ["NPI 1234567890"]
```

**Your format for a built-in type.** Record numbers differ between organizations. This drops the built-in patterns for them and uses yours:

```toml
[[detect.types]]
name = "MEDICAL_RECORD_NUMBER"
replace_built_in = true
patterns = ['\bK\d{7}\b']
```

## What an entry can hold

Only `name` is always needed. An entry for a new type also needs `patterns`, `words`, `words_file` or `keys`.

| Setting | What it does |
|---|---|
| `name` | Capital letters, digits and underscores, as in `BADGE_NUMBER`. One entry per name. |
| `patterns` | Regular expressions. Each is a string, or a table with a `regex` and its own `score`. The whole match is redacted; use `(?<=...)` to look at what comes before without redacting it. |
| `words` | Words and phrases, found whole. Any run of spaces or line breaks matches a space. |
| `words_file` | A file with one word or phrase a line, relative to the policy's folder. Blank lines and lines starting with `#` are skipped. An edit to it is picked up like an edit to the policy. |
| `case_sensitive` | `false` by default, for the entry's patterns and words. |
| `score` | How sure a match is, 0 to 1. 0.9 by default. |
| `context` | Single words that raise the score of a match when they come shortly before it, or right after. Plurals and capitals don't matter. |
| `checksum` | Drops a pattern's match that fails the check: `luhn`, `npi`, `dea`, `iban`, `ssn`, `uuid`, `mac`, `ip` or `bitcoin`. `luhn` and `npi` look at the digits only. |
| `keys` | Patterns for attribute and JSON keys whose whole value is this type, whatever it holds, numbers and nested values included. Write them in lower snake case: `badge_id` also matches `badgeId`, `badge.id` and `staff.badge_id`. In plain text, `badge_id=...` counts too. |
| `must_match` | Texts in which the type must be found with a score that counts. |
| `must_not_match` | Texts in which it must not be. |
| `enabled` | `false` turns the type off. |
| `replace_built_in` | `true` drops a built-in type's own patterns and context words, leaving only this entry's. |

Patterns run on qedact's own engine, which takes time in proportion to the text whatever the pattern, so a bad one can't stall the service. It supports lookahead and lookbehind but not backreferences. `^` and `$` match at line ends, and `.` matches a line break.

## Changing a built-in type

Use a built-in type's name, and set only what you want to change. `qedact check --types` lists the names.

| To | Write |
|---|---|
| turn it off | `enabled = false` |
| find more | `patterns`, `words` or `keys`, which are added to the built-in ones |
| find only your format | `replace_built_in = true` with your `patterns` |
| change how sure its matches are | `score`, which then applies to all its built-in patterns |
| name more words that make it likely | `context`, which is added to the built-in words |

`score`, `context` and `replace_built_in` act on patterns. `PERSON`, `LOCATION` and `DATE_TIME` are also found by the name models, whose hits they don't change; `enabled = false` turns those off too.

These work with your names and the built-in ones alike (see [configuration](configuration.md)):
- `[detect.entity_thresholds]`: the score a type needs to count.
- `[detect.keys] entities`: types looked for in the names of attributes, not just their values.
- `[detect.keyed_values]`: keys that usually hold a type. Weaker than `keys`: placeholders and shared account names are left alone, and it applies to `key=value` in text only.
- `[prompts] block` and `flag`: refuse a chat request that holds the type, or let it through with a finding.

### Passwords and keys

Passwords, API keys, tokens and private keys are found as `SECRET`, on by default. To leave them alone:

```toml
[[detect.types]]
name = "SECRET"
enabled = false
```

Values under keys in `[keys] redact`, such as an `authorization` header, are still redacted, since that goes by the key's name.

### UUIDs

A random UUID says nothing about a person by itself, and redacting one breaks the links between traces, tool calls and their results. So the shipped policy turns the type off:

```toml
[[detect.types]]
name = "UUID"
enabled = false
```

A UUID is still redacted where something says whose it is: under a key in `[keys] redact`, such as `patient.id`, or after one in `[detect.keyed_values]`, as in `patient_id=…`. If your UUIDs identify people elsewhere, remove the entry to redact every one, or replace it to redact only those near certain words:

```toml
[[detect.types]]
name = "UUID"
score = 0.1
context = ["patient", "chart", "member"]
```

## Good to know

- When two types match the same text, the higher score names it. It is redacted either way.
- A pattern of yours is trusted over qedact's rule that machine timestamps aren't personal: a ten-digit type also matches ten-digit epoch times. Use context words or a prefix to tell them apart.
- Text shorter than `min_length` (3) isn't scanned.
- Try a new pattern on ordinary lines from your own logs with `qedact check`, not only on lines that should match.
