use std::time::{Duration, Instant};

use cli::{environment, fail, Flags};
use http::{Client, Headers, Url};
use synth::Patient;

const USAGE: &str = "promptload [--proxy URL] [--mock URL] [--scale PERCENT]

Measures the latency qedact's prompt adapter adds to a chat request: the same synthetic requests,
of about 200 B, 2 KB, 20 KB and 100 KB of clinical text with PHI in it, sent one at a time
straight to mock-llm and then through the adapter, whole replies, every reply restored. Fresh
requests carry text the adapter hasn't seen; repeats send each body again, as a conversation
resends its history. --scale shrinks or grows the request counts (100).
The environment can also set PROXY_URL and MOCK_URL.";

const SIZES: [(&str, usize, usize); 4] = [("200 B", 200, 300), ("2 KB", 2_000, 200), ("20 KB", 20_000, 60), ("100 KB", 100_000, 20)];
const REQUEST_TIMEOUT: Duration = Duration::from_secs(300);
const WARMUP_REQUESTS: usize = 5;

const PROSE: [&str; 6] = [
    "Vitals stable overnight, afebrile, tolerating a regular diet.",
    "Continue current medications and recheck the basic metabolic panel in the morning.",
    "Discussed the plan with the care team; no changes to code status.",
    "Pain controlled on scheduled acetaminophen, ambulating in the hallway with assistance.",
    "Wound clean, dry and intact without erythema.",
    "Will follow up on the pending cultures before discharge.",
];

fn quoted(text: &str) -> String {
    let mut out = String::new();
    json::write_string(&mut out, text);
    out
}

fn line_about(patient: &Patient, line: usize) -> String {
    match line % 4 {
        0 => format!("Seen {} (MRN {}), born {}, for follow up.", patient.full_name(), patient.medical_record_number, patient.birth_date_iso()),
        1 => format!("Call back at {} or write to {} with the results.", patient.phone, patient.email),
        2 => format!("Lives at {}, {}; member id {}.", patient.street, patient.city_state_zip, patient.member_id),
        _ => format!("Dr. {} reviewed the chart for {} today.", patient.last_name, patient.first_name),
    }
}

pub fn clinical_text(request: u32, size: usize) -> String {
    let mut text = String::new();
    let mut line = 0;
    while text.len() < size {
        let patient = Patient::new(request, line as u64 / 8, (line % 8) as u32);
        let sentence = if line % 2 == 0 { line_about(&patient, line / 2) } else { PROSE[line % PROSE.len()].to_string() };
        text.push_str(&sentence);
        text.push(if line % 3 == 2 { '\n' } else { ' ' });
        line += 1;
    }
    let mut cut = size.min(text.len());
    while !text.is_char_boundary(cut) {
        cut -= 1;
    }
    text.truncate(cut);
    text
}

fn chat_body(text: &str) -> String {
    format!(r#"{{"model":"mock/echo","messages":[{{"role":"system","content":"You summarize clinical notes."}},{{"role":"user","content":{}}}]}}"#, quoted(text))
}

fn client(url: &str) -> Client {
    Client::new(&Url::parse(url).unwrap_or_else(|error| fail(&format!("{url}: {error}"))), REQUEST_TIMEOUT)
}

fn headers() -> Headers {
    let mut headers = Headers::new();
    headers.add("Content-Type", "application/json");
    headers.add("X-Title", "promptload");
    headers
}

fn time_request(client: &Client, body: &str) -> Duration {
    let started = Instant::now();
    match client.send("POST", "/api/v1/chat/completions", &headers(), body.as_bytes()) {
        Ok(response) if response.status == 200 => started.elapsed(),
        Ok(response) => fail(&format!("status {}: {}", response.status, String::from_utf8_lossy(&response.body).chars().take(200).collect::<String>())),
        Err(error) => fail(&format!("request failed: {error}")),
    }
}

pub fn percentile(sorted: &[Duration], fraction: f64) -> Duration {
    if sorted.is_empty() {
        return Duration::ZERO;
    }
    let rank = ((sorted.len() as f64 * fraction).ceil() as usize).clamp(1, sorted.len());
    sorted[rank - 1]
}

fn timings(client: &Client, bodies: &[String]) -> Vec<Duration> {
    let mut durations: Vec<Duration> = bodies.iter().map(|body| time_request(client, body)).collect();
    durations.sort();
    durations
}

fn milliseconds(duration: Duration) -> String {
    format!("{:8.2}", duration.as_secs_f64() * 1000.0)
}

fn added(proxied: Duration, direct: Duration) -> Duration {
    proxied.saturating_sub(direct)
}

fn main() {
    let mut proxy_url = environment("PROXY_URL").unwrap_or_else(|| "http://localhost:14790".to_string());
    let mut mock_url = environment("MOCK_URL").unwrap_or_else(|| "http://localhost:14791".to_string());
    let mut scale: usize = 100;
    let mut flags = Flags::new(USAGE);
    while let Some(flag) = flags.next_flag() {
        match flag.as_str() {
            "--proxy" => proxy_url = flags.value(&flag),
            "--mock" => mock_url = flags.value(&flag),
            "--scale" => scale = flags.number(&flag),
            _ => flags.unknown(&flag),
        }
    }
    let (proxy, mock) = (client(&proxy_url), client(&mock_url));
    for request in 0..WARMUP_REQUESTS {
        let body = chat_body(&clinical_text(0xFFFF_0000 + request as u32, 2_000));
        time_request(&proxy, &body);
        time_request(&mock, &body);
    }
    println!("latency qedact adds to a chat request, in milliseconds: through {proxy_url} minus straight to {mock_url}");
    println!("{:<8} {:>6} {:<7} {:>8} {:>8} {:>8} {:>8} {:>9} {:>9}", "size", "sent", "text", "direct50", "direct99", "proxy50", "proxy99", "added p50", "added p99");
    for (label, size, count) in SIZES {
        let count = (count * scale / 100).max(1);
        let bodies: Vec<String> = (0..count).map(|request| chat_body(&clinical_text(size as u32 ^ (request as u32) << 8, size))).collect();
        let direct = timings(&mock, &bodies);
        let fresh = timings(&proxy, &bodies);
        let repeated = timings(&proxy, &bodies);
        for (kind, proxied) in [("fresh", &fresh), ("repeat", &repeated)] {
            let (direct_50, direct_99) = (percentile(&direct, 0.50), percentile(&direct, 0.99));
            let (proxy_50, proxy_99) = (percentile(proxied, 0.50), percentile(proxied, 0.99));
            println!(
                "{label:<8} {count:>6} {kind:<7} {} {} {} {} {} {}",
                milliseconds(direct_50),
                milliseconds(direct_99),
                milliseconds(proxy_50),
                milliseconds(proxy_99),
                milliseconds(added(proxy_50, direct_50)),
                milliseconds(added(proxy_99, direct_99))
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texts_have_their_size_and_differ_between_requests() {
        for size in [200, 2_000, 20_000] {
            let text = clinical_text(1, size);
            assert!(text.len() <= size && text.len() + 4 >= size, "{} for {size}", text.len());
        }
        assert_ne!(clinical_text(1, 2_000), clinical_text(2, 2_000));
        assert!(json::parse(&chat_body(&clinical_text(3, 500))).is_ok());
    }

    #[test]
    fn percentiles_take_the_nearest_rank() {
        let sorted: Vec<Duration> = (1..=100).map(Duration::from_millis).collect();
        assert_eq!(percentile(&sorted, 0.50), Duration::from_millis(50));
        assert_eq!(percentile(&sorted, 0.99), Duration::from_millis(99));
        assert_eq!(percentile(&sorted[..1], 0.99), Duration::from_millis(1));
    }
}
