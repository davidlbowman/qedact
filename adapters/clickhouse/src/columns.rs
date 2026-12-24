use json::Value;
use json_redaction::Step;

struct Column {
    name: String,
    data_type: String,
}

pub struct Columns {
    columns: Vec<Column>,
}

fn split_arguments(inside: &str) -> Vec<&str> {
    let mut arguments = Vec::new();
    let mut depth = 0usize;
    let mut quote = None;
    let mut is_escaped = false;
    let mut start = 0;
    for (at, byte) in inside.bytes().enumerate() {
        match (quote, byte) {
            _ if is_escaped => is_escaped = false,
            (Some(_), b'\\') => is_escaped = true,
            (Some(open), _) if open == byte => quote = None,
            (Some(_), _) => {}
            (None, b'\'' | b'`' | b'"') => quote = Some(byte),
            (None, b'(') => depth += 1,
            (None, b')') => depth = depth.saturating_sub(1),
            (None, b',') if depth == 0 => {
                arguments.push(inside[start..at].trim());
                start = at + 1;
            }
            _ => {}
        }
    }
    let last = inside[start..].trim();
    if !last.is_empty() {
        arguments.push(last);
    }
    arguments
}

fn split_type(data_type: &str) -> (&str, Vec<&str>) {
    let data_type = data_type.trim();
    match data_type.split_once('(') {
        Some((name, rest)) => (name.trim(), split_arguments(rest.trim_end().strip_suffix(')').unwrap_or(rest))),
        None => (data_type, Vec::new()),
    }
}

fn split_named(argument: &str) -> Option<(String, &str)> {
    if let Some(quoted) = argument.strip_prefix('`') {
        let mut name = String::new();
        let mut characters = quoted.char_indices();
        while let Some((at, character)) = characters.next() {
            match character {
                '`' => return Some((name, quoted[at + 1..].trim())),
                '\\' => name.push(characters.next()?.1),
                _ => name.push(character),
            }
        }
        return None;
    }
    let (name, data_type) = argument.split_once(char::is_whitespace)?;
    (!name.contains('(')).then(|| (name.to_string(), data_type.trim()))
}

fn dotted(steps: &[Step]) -> String {
    let names: Vec<&str> = steps.iter().filter_map(|step| if let Step::Member(name) = step { Some(name.as_str()) } else { None }).collect();
    names.join(".")
}

fn element<'arguments>(arguments: &[&'arguments str], step: &Step) -> Option<&'arguments str> {
    match step {
        Step::Item(index) => arguments.get(*index).map(|argument| split_named(argument).map_or(*argument, |(_, data_type)| data_type)),
        Step::Member(name) => arguments.iter().filter_map(|argument| split_named(argument)).find(|(known, _)| known == name).map(|(_, data_type)| data_type),
    }
}

fn holds_text(data_type: &str, steps: &[Step]) -> bool {
    let (name, arguments) = split_type(data_type);
    let first = arguments.first().copied();
    let (step, below) = (steps.first(), steps.get(1..).unwrap_or(&[]));
    match (name, first, step) {
        ("Nullable" | "LowCardinality", Some(inner), _) => holds_text(inner, steps),
        ("SimpleAggregateFunction", _, _) => arguments.get(1).is_some_and(|inner| holds_text(inner, steps)),
        ("String" | "Dynamic", _, _) => true,
        ("Array", Some(inner), Some(Step::Item(_))) => holds_text(inner, below),
        ("Map", Some(_), Some(Step::Member(_))) => arguments.get(1).is_some_and(|inner| holds_text(inner, below)),
        ("Tuple", _, Some(step)) => element(&arguments, step).is_some_and(|inner| holds_text(inner, below)),
        ("Nested", _, Some(Step::Item(_))) => below.first().and_then(|step| element(&arguments, step)).is_some_and(|inner| holds_text(inner, &below[1..])),
        ("Variant", _, _) => arguments.iter().any(|argument| holds_text(argument, steps)),
        ("JSON", _, _) => {
            let path = dotted(steps);
            let hinted = arguments.iter().filter_map(|argument| split_named(argument)).find(|(known, _)| *known == path);
            hinted.map_or(true, |(_, data_type)| holds_text(data_type, &[]))
        }
        _ => false,
    }
}

fn holds_renamed(data_type: &str, above: &[Step]) -> bool {
    let (name, arguments) = split_type(data_type);
    let below = above.get(1..).unwrap_or(&[]);
    match (name, arguments.first(), above.first()) {
        ("Nullable" | "LowCardinality", Some(inner), _) => holds_renamed(inner, above),
        ("String" | "Dynamic" | "JSON", _, _) => true,
        ("Map", Some(key), None) => holds_text(key, &[]),
        ("Map", _, Some(_)) => arguments.get(1).is_some_and(|inner| holds_renamed(inner, below)),
        ("Array", Some(inner), Some(_)) => holds_renamed(inner, below),
        ("Tuple", _, Some(step)) => element(&arguments, step).is_some_and(|inner| holds_renamed(inner, below)),
        _ => false,
    }
}

impl Columns {
    pub fn parse(described: &str) -> Option<Columns> {
        let mut columns = Vec::new();
        for line in described.lines().filter(|line| !line.trim().is_empty()) {
            let row = json::parse(line).ok()?;
            let text = |key: &str| row.get(key).and_then(Value::as_str).map(str::to_string);
            columns.push(Column { name: text("name")?, data_type: text("type")? });
        }
        Some(Columns { columns })
    }

    fn type_of(&self, name: &str) -> Option<&str> {
        self.columns.iter().find(|column| column.name == name).map(|column| column.data_type.as_str())
    }

    pub fn known(&self, steps: &[Step]) -> Option<(&str, &str)> {
        let Some(Step::Member(name)) = steps.first() else { return None };
        let nested = steps.iter().skip(1).find_map(|step| if let Step::Member(member) = step { Some(format!("{name}.{member}")) } else { None });
        let is_it = |column: &&Column| column.name == *name || nested.as_ref() == Some(&column.name);
        self.columns.iter().find(is_it).map(|column| (column.name.as_str(), column.data_type.as_str()))
    }

    pub fn holds_text(&self, steps: &[Step]) -> bool {
        let Some(Step::Member(name)) = steps.first() else { return false };
        if let Some(data_type) = self.type_of(name) {
            return holds_text(data_type, &steps[1..]);
        }
        let Some((_, data_type)) = self.known(steps) else { return true };
        match (steps.get(1), split_type(data_type)) {
            (Some(Step::Item(_)), ("Array", arguments)) => arguments.first().is_some_and(|inner| holds_text(inner, steps.get(3..).unwrap_or(&[]))),
            _ => holds_text(data_type, &steps[2..]),
        }
    }

    pub fn may_rename(&self, steps: &[Step]) -> bool {
        let (Some(Step::Member(column)), Some((_, above))) = (steps.first(), steps.split_last()) else { return false };
        !above.is_empty() && self.type_of(column).is_some_and(|data_type| holds_renamed(data_type, &above[1..]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn steps(path: &str) -> Vec<Step> {
        path.split('/').map(|part| part.parse().map_or_else(|_| Step::Member(part.to_string()), Step::Item)).collect()
    }

    fn columns() -> Columns {
        let types = [
            ("id", "UInt64"),
            ("name", "LowCardinality(Nullable(String))"),
            ("code", "FixedString(8)"),
            ("seen", "DateTime64(3, 'UTC')"),
            ("kind", "Enum8('String, (a)' = 1, 'b' = 2)"),
            ("tags", "Array(Nullable(String))"),
            ("counts", "Array(UInt8)"),
            ("labels", "Map(String, String)"),
            ("totals", "Map(LowCardinality(String), UInt64)"),
            ("where", "Tuple(\n    street String,\n    `door ``no` UInt8,\n    `a\\`b` String)"),
            ("pair", "Tuple(String, UInt8)"),
            ("steps.note", "Array(String)"),
            ("steps.took", "Array(UInt32)"),
            ("visits", "Nested(note String, took UInt32)"),
            ("raw", "JSON(patient.age UInt8, SKIP noise)"),
            ("any", "Variant(Array(UInt8), String)"),
            ("total", "SimpleAggregateFunction(anyLast, String)"),
        ];
        Columns { columns: types.map(|(name, data_type)| Column { name: name.to_string(), data_type: data_type.to_string() }).into_iter().collect() }
    }

    #[test]
    fn a_label_goes_only_where_the_type_holds_text() {
        let columns = columns();
        for path in ["name", "tags/3", "labels/any key", "where/street", "where/a`b", "where/0", "pair/0", "steps/note/0", "steps/1/note", "steps.note/0", "visits/0/note", "raw/patient/name", "raw/visits/0", "any", "total"] {
            assert!(columns.holds_text(&steps(path)), "{path}");
        }
        for path in ["id", "seen", "code", "kind", "counts/0", "totals/a", "pair/1", "steps/took/0", "steps/0/took", "visits/0/took", "raw/patient/age", "tags", "labels", "where/missing", "pair/7"] {
            assert!(!columns.holds_text(&steps(path)), "{path}");
        }
        for unknown_to_the_table in ["missing", "steps/missing/0"] {
            assert!(columns.holds_text(&steps(unknown_to_the_table)) && columns.known(&steps(unknown_to_the_table)).is_none());
        }
    }

    #[test]
    fn a_name_is_replaced_only_where_names_are_data() {
        let columns = columns();
        for path in ["labels/key", "totals/key", "raw/any/key", "raw/key"] {
            assert!(columns.may_rename(&steps(path)), "{path}");
        }
        for path in ["name", "where/street", "steps/note", "visits/0/note", "missing/key", "missing"] {
            assert!(!columns.may_rename(&steps(path)), "{path}");
        }
    }

    #[test]
    fn reads_what_describe_answers() {
        let columns = Columns::parse("{\"name\":\"id\",\"type\":\"UInt64\",\"comment\":\"\"}\n{\"name\":\"a\",\"type\":\"Tuple(\\n    b String)\"}\n").unwrap();
        assert_eq!(columns.known(&steps("id")), Some(("id", "UInt64")));
        assert!(columns.holds_text(&steps("a/b")));
        assert!(Columns::parse("Code: 60. DB::Exception").is_none());
    }
}
