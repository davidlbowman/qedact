use std::io::Write;
use std::time::{SystemTime, UNIX_EPOCH};

pub enum Field<'value> {
    Text(&'value str),
    Number(u64),
    Flag(bool),
}

pub fn now_nanos() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|elapsed| elapsed.as_nanos() as u64).unwrap_or(0)
}

fn write_line(level: &str, message: &str, fields: &[(&str, Field)]) {
    let mut line = String::new();
    line.push_str("{\"time_unix_ms\":");
    line.push_str(&(now_nanos() / 1_000_000).to_string());
    line.push_str(",\"level\":");
    json::write_string(&mut line, level);
    line.push_str(",\"message\":");
    json::write_string(&mut line, message);
    for (name, value) in fields {
        line.push(',');
        json::write_string(&mut line, name);
        line.push(':');
        match value {
            Field::Text(text) => json::write_string(&mut line, text),
            Field::Number(number) => line.push_str(&number.to_string()),
            Field::Flag(flag) => line.push_str(if *flag { "true" } else { "false" }),
        }
    }
    line.push_str("}\n");
    let _ = std::io::stderr().write_all(line.as_bytes());
}

pub fn info(message: &str, fields: &[(&str, Field)]) {
    write_line("info", message, fields)
}

pub fn warn(message: &str, fields: &[(&str, Field)]) {
    write_line("warn", message, fields)
}

pub fn error(message: &str, fields: &[(&str, Field)]) {
    write_line("error", message, fields)
}

pub fn fail(message: &str) -> ! {
    error(message, &[]);
    std::process::exit(2)
}
