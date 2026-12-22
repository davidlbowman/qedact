use std::io::BufRead;

pub fn read_strings() -> Vec<String> {
    let mut texts = Vec::new();
    for line in std::io::stdin().lock().lines() {
        let line = line.unwrap_or_default();
        match json::parse(&line) {
            Ok(json::Value::String(text)) => texts.push(text),
            _ => {
                eprintln!("not a JSON string: {line}");
                std::process::exit(1);
            }
        }
    }
    texts
}
