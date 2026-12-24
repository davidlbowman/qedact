mod configuration;
mod delivery;
mod export;
mod journal;
mod metrics;
mod upstream;

use std::io;
use std::net::{TcpListener, TcpStream};
use std::time::{Duration, Instant};

use http::{Limits, Request, ServerConfig};
use otlp::Signal;
use service::listener::{cannot_listen, Listener, IDLE_CONNECTION_TIMEOUT};
use service::{Adapter, Service, TelemetrySink};
use telemetry::log::{fail, Field};
use telemetry::metrics::Metrics;

pub use configuration::{Listening, Settings};

use configuration::{QueueSettings, QueueStorage, OFF};
use delivery::{Delivery, SendingQueue};

const MAX_HEAD: usize = 64 * 1024;
const TLS_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);

pub struct OtlpAdapter {
    delivery: Delivery,
    max_body: usize,
    listening: Listening,
}

impl OtlpAdapter {
    pub fn open(settings: Settings, metrics: &Metrics) -> OtlpAdapter {
        let queue = settings.queue.map(|queue_settings| open_queue(queue_settings, metrics));
        OtlpAdapter { delivery: Delivery { upstream: settings.upstream, queue }, max_body: settings.max_body, listening: settings.listening }
    }

    fn serve_grpc(&self, service: &Service, listen: &str) {
        let limits = grpc::Limits::new(self.max_body);
        let connections = self.listening.grpc_connections;
        let handler = |call: &grpc::Call| export::answer_grpc(self, service, call);
        let listener = TcpListener::bind(listen).unwrap_or_else(|error| cannot_listen(listen, &error));
        match self.listening.tls.as_ref().map(|tls| &tls.grpc) {
            None => grpc::serve_on(&listener, connections, limits, IDLE_CONNECTION_TIMEOUT, &|tcp: TcpStream| Ok(tcp), &grpc::OTLP_METHODS, handler),
            Some(config) => grpc::serve_on(
                &listener,
                connections,
                limits,
                IDLE_CONNECTION_TIMEOUT,
                &|tcp: TcpStream| accept_tls(tcp, config),
                &grpc::OTLP_METHODS,
                handler,
            ),
        }
    }

    fn serve_http(&self, service: &Service, listen: &str) {
        let limits = Limits { max_head: MAX_HEAD, max_body: self.max_body };
        let listener = Listener { address: listen, threads: self.listening.http_threads, limits, tls: self.listening.tls.as_ref().map(|tls| &tls.http) };
        listener.serve(|request: &Request| export::answer_http(self, service, request));
    }
}

impl Adapter for OtlpAdapter {
    fn status(&self) -> Vec<(&'static str, Field<'_>)> {
        vec![
            ("listen", Field::Text(self.listening.http_listen.as_deref().unwrap_or(OFF))),
            ("grpc", Field::Text(self.listening.grpc_listen.as_deref().unwrap_or(OFF))),
            ("tls", Field::Flag(self.listening.tls.is_some())),
            ("queue", Field::Text(self.delivery.queue.as_ref().map_or(OFF, |queue| queue.storage_name()))),
        ]
    }

    fn serve(&self, service: &Service, _: &dyn TelemetrySink) {
        std::thread::scope(|scope| {
            if let Some(queue) = &self.delivery.queue {
                for _ in 0..queue.consumers {
                    scope.spawn(|| self.delivery.consume(&service.metrics));
                }
            }
            if let Some(grpc_listen) = &self.listening.grpc_listen {
                scope.spawn(|| self.serve_grpc(service, grpc_listen));
            }
            if let Some(http_listen) = &self.listening.http_listen {
                self.serve_http(service, http_listen);
            }
        });
    }

    fn wait_until_sent(&self, deadline: Instant) -> usize {
        self.delivery.wait_until_sent(deadline)
    }

    fn keeps_unsent_on_disk(&self) -> bool {
        self.delivery.queue.as_ref().is_some_and(|queue| queue.is_on_disk())
    }
}

impl TelemetrySink for OtlpAdapter {
    fn send(&self, signal: Signal, request: &[u8], metrics: &Metrics) {
        self.delivery.hand_off_own(signal, request, metrics);
    }
}

fn open_queue(settings: QueueSettings, metrics: &Metrics) -> SendingQueue {
    match settings.storage {
        QueueStorage::Memory => SendingQueue::new(settings.limits, settings.consumers, settings.backoff, metrics),
        QueueStorage::Disk { folder } => SendingQueue::on_disk(settings.limits, settings.consumers, settings.backoff, &folder, metrics)
            .unwrap_or_else(|error| fail(&format!("the queue folder: {error}"))),
    }
}

struct TlsTransport(tls::TlsStream<TcpStream>);

impl http2::Transport for TlsTransport {
    type Reader = tls::TlsReader;
    type Writer = tls::TlsWriter;

    fn split(self) -> io::Result<(tls::TlsReader, tls::TlsWriter)> {
        self.0.split()
    }

    fn close(writer: &mut tls::TlsWriter) {
        writer.close()
    }
}

fn accept_tls(tcp: TcpStream, config: &ServerConfig) -> io::Result<TlsTransport> {
    let socket = tcp.try_clone()?;
    socket.set_read_timeout(Some(TLS_HANDSHAKE_TIMEOUT))?;
    let stream = tls::TlsStream::accept(tcp, config).map_err(|error| io::Error::new(io::ErrorKind::Other, error.to_string()))?;
    socket.set_read_timeout(Some(IDLE_CONNECTION_TIMEOUT))?;
    Ok(TlsTransport(stream))
}
