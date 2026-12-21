use otlp::Signal;

const GZIP_MAGIC: [u8; 2] = [0x1f, 0x8b];
const MAX_INFLATED_FILE: usize = 4 * 1024 * 1024 * 1024;

#[derive(Debug)]
pub struct ExportRequest {
    pub signal: Signal,
    pub protobuf: Vec<u8>,
}

pub fn files_in(inputs: &[String]) -> Result<Vec<String>, String> {
    let mut files = Vec::new();
    for input in inputs {
        let metadata = std::fs::metadata(input).map_err(|error| format!("{input}: {error}"))?;
        if metadata.is_dir() {
            let mut entries: Vec<String> = std::fs::read_dir(input)
                .map_err(|error| format!("{input}: {error}"))?
                .filter_map(|entry| entry.ok())
                .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
                .map(|entry| entry.path().to_string_lossy().to_string())
                .collect();
            entries.sort();
            files.extend(entries);
        } else {
            files.push(input.clone());
        }
    }
    Ok(files)
}

pub fn read_requests(path: &str) -> Result<Vec<ExportRequest>, String> {
    let raw = std::fs::read(path).map_err(|error| format!("{path}: {error}"))?;
    let contents = if raw.starts_with(&GZIP_MAGIC) {
        gzip::decompress(&raw, MAX_INFLATED_FILE).map_err(|error| format!("{path}: bad gzip: {error:?}"))?
    } else {
        raw
    };
    if contents.trim_ascii_start().starts_with(b"{") {
        json_requests(&contents).map_err(|error| format!("{path}: {error}"))
    } else {
        let signal = signal_named_in(path).ok_or_else(|| format!("{path}: a protobuf body needs traces, logs or metrics in its file name"))?;
        Ok(vec![ExportRequest { signal, protobuf: contents }])
    }
}

fn json_requests(contents: &[u8]) -> Result<Vec<ExportRequest>, String> {
    if let Ok((signal, protobuf)) = otlp::json::decode_any_signal(contents) {
        return Ok(vec![ExportRequest { signal, protobuf }]);
    }
    let mut requests = Vec::new();
    for (line_index, line) in contents.split(|&byte| byte == b'\n').enumerate() {
        if line.trim_ascii().is_empty() {
            continue;
        }
        let (signal, protobuf) = otlp::json::decode_any_signal(line).map_err(|error| format!("line {}: not an OTLP/JSON export request: {error:?}", line_index + 1))?;
        requests.push(ExportRequest { signal, protobuf });
    }
    Ok(requests)
}

fn signal_named_in(path: &str) -> Option<Signal> {
    let file_name = path.rsplit('/').next().unwrap_or(path).to_ascii_lowercase();
    [(Signal::Traces, "trace"), (Signal::Logs, "log"), (Signal::Metrics, "metric")]
        .into_iter()
        .find(|(_, word)| file_name.contains(word))
        .map(|(signal, _)| signal)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_the_signal_of_a_protobuf_body_by_its_file_name() {
        assert_eq!(signal_named_in("captured/000001-traces.pb"), Some(Signal::Traces));
        assert_eq!(signal_named_in("/tmp/LOGS.bin"), Some(Signal::Logs));
        assert_eq!(signal_named_in("a/metrics/x-metrics.pb"), Some(Signal::Metrics));
        assert_eq!(signal_named_in("body.pb"), None);
    }

    #[test]
    fn reads_one_json_body_or_json_lines_of_any_signal() {
        let logs = r#"{"resourceLogs":[{"scopeLogs":[{"logRecords":[{"body":{"stringValue":"hi"}}]}]}]}"#;
        let traces = r#"{"resourceSpans":[{"scopeSpans":[{"spans":[{"name":"GET /"}]}]}]}"#;
        let pretty = format!("{{\n  \"resourceLogs\": {}\n}}", &logs["{\"resourceLogs\":".len()..logs.len() - 1]);
        assert_eq!(json_requests(pretty.as_bytes()).unwrap().len(), 1);
        let lines = format!("{logs}\n{traces}\n\n");
        let signals: Vec<Signal> = json_requests(lines.as_bytes()).unwrap().into_iter().map(|request| request.signal).collect();
        assert_eq!(signals, vec![Signal::Logs, Signal::Traces]);
        assert!(json_requests(b"{\"resourceLogs\":[]}\nnot json\n").unwrap_err().starts_with("line 2"));
    }
}
