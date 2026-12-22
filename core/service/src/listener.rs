use std::io;
use std::time::Duration;

use http::{Limits, Request, Responder, Response, ServerConfig};
use telemetry::log::fail;

pub const IDLE_CONNECTION_TIMEOUT: Duration = Duration::from_secs(120);

pub struct Listener<'a> {
    pub address: &'a str,
    pub threads: usize,
    pub limits: Limits,
    pub tls: Option<&'a ServerConfig>,
}

impl Listener<'_> {
    pub fn serve(self, handler: impl Fn(&Request) -> Response + Sync) {
        let address = self.address;
        let served = http::serve_with(address, self.threads, self.limits, IDLE_CONNECTION_TIMEOUT, self.tls, handler);
        served.unwrap_or_else(|error| cannot_listen(address, &error));
    }

    pub fn serve_streaming(self, handler: impl Fn(&Request, &mut Responder) -> Option<Response> + Sync) {
        let address = self.address;
        let served = http::serve_streaming(address, self.threads, self.limits, IDLE_CONNECTION_TIMEOUT, self.tls, handler);
        served.unwrap_or_else(|error| cannot_listen(address, &error));
    }
}

pub fn cannot_listen(address: &str, error: &io::Error) -> ! {
    fail(&format!("listen on {address}: {error}"))
}
