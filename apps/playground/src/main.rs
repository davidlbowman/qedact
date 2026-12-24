mod coverage;
mod inspection;
mod page;
mod reasons;
mod server;
#[cfg(test)]
mod tests;

use std::time::Duration;

use http::{Client, Headers, Limits, Request, Url};
use settings::text_or;

use crate::inspection::Inspector;
use crate::server::{Playground, LARGEST_REQUEST};

const USAGE: &str = "playground: a local page to paste text into and see what qedact redacts.

It loads the policy's models that are present, says on the page which those are, and works
with the pattern rules alone when there are none. What is pasted is never logged or stored.

  PLAYGROUND_LISTEN  the address to listen on (127.0.0.1:14880)
  PLAYGROUND_POLICY  the policy (apps/qedact/qedact.toml)
  PLAYGROUND_MODELS  the models' folder (models)
  NER_THREADS        threads for the models

playground healthcheck exits 0 if the playground on this host answers.";

const DEFAULT_LISTEN: &str = "127.0.0.1:14880";
const DEFAULT_POLICY: &str = "apps/qedact/qedact.toml";
const DEFAULT_MODELS: &str = "models";
const SERVER_THREADS: usize = 8;
const IDLE: Duration = Duration::from_secs(30);
const HEALTHCHECK_TIMEOUT: Duration = Duration::from_secs(5);

fn fail(message: &str) -> ! {
    eprintln!("playground: {message}");
    std::process::exit(2)
}

fn local_address(listen: &str) -> String {
    format!("127.0.0.1:{}", listen.rsplit(':').next().unwrap_or_default())
}

fn healthcheck(listen: &str) -> bool {
    let Ok(url) = Url::parse(&format!("http://{}", local_address(listen))) else { return false };
    Client::new(&url, HEALTHCHECK_TIMEOUT).send("GET", "/healthz", &Headers::new(), b"").is_ok_and(|response| response.status == 200)
}

fn main() {
    let listen = text_or("PLAYGROUND_LISTEN", DEFAULT_LISTEN);
    match std::env::args().nth(1).as_deref() {
        Some("-h") | Some("--help") => {
            println!("{USAGE}");
            return;
        }
        Some("healthcheck") => std::process::exit(if healthcheck(&listen) { 0 } else { 1 }),
        Some(other) => fail(&format!("unknown argument {other}; see playground --help")),
        None => {}
    }
    let policy_path = text_or("PLAYGROUND_POLICY", DEFAULT_POLICY);
    let policy_text = std::fs::read_to_string(&policy_path).unwrap_or_else(|error| fail(&format!("{policy_path}: {error}")));
    let models_folder = text_or("PLAYGROUND_MODELS", DEFAULT_MODELS);
    let inspector = Inspector::load(&policy_text, &models_folder).unwrap_or_else(|error| fail(&error));
    println!("{}", inspector.coverage.headline);
    println!("{}", inspector.coverage.detail);
    if let Some(command) = inspector.coverage.command {
        println!("For the full set: {command}");
    }
    let playground = Playground::new(inspector);
    println!("Open http://{} (Ctrl-C stops it)", local_address(&listen));
    let limits = Limits { max_body: LARGEST_REQUEST, ..Limits::default() };
    if let Err(error) = http::serve(&listen, SERVER_THREADS, limits, IDLE, |request: &Request| playground.answer(request)) {
        fail(&format!("listen on {listen}: {error}"));
    }
}
