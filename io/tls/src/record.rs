//! The record layer (RFC 8446, section 5), and the stream that carries a connection.

use crate::error::{unexpected, Alert, Error};
use crate::suite::{Suite, TrafficKeys};
use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::sync::{Arc, Mutex};

pub const CHANGE_CIPHER_SPEC: u8 = 20;
pub const ALERT: u8 = 21;
pub const HANDSHAKE: u8 = 22;
pub const APPLICATION_DATA: u8 = 23;

/// The most plaintext in one record.
pub const MAX_PLAINTEXT: usize = 1 << 14;
/// The longest handshake message we take: room for long certificate chains.
pub const MAX_HANDSHAKE: usize = 1 << 18;
/// Records under one key before we update it ourselves, well inside AES-GCM's limits.
const UPDATE_AFTER: u64 = 1 << 24;

/// A TLS 1.3 connection over a byte stream, such as a `TcpStream`. It reads and writes
/// application data once `connect` or `accept` has made the handshake.
pub struct TlsStream<S> {
    pub(crate) io: S,
    pub(crate) read_keys: Option<TrafficKeys>,
    pub(crate) write_keys: Option<TrafficKeys>,
    /// Bytes from the peer, not yet made into records.
    incoming: Vec<u8>,
    /// Handshake bytes not yet made into messages.
    pub(crate) handshake: Vec<u8>,
    /// Application data ready for `read`.
    plaintext: Vec<u8>,
    plain_at: usize,
    /// During the handshake, a peer's change_cipher_spec is ignored.
    pub(crate) handshaking: bool,
    /// The peer sent close_notify.
    pub(crate) read_closed: bool,
    pub(crate) write_closed: bool,
    /// A fatal error stops the connection for good.
    pub(crate) failed: Option<Error>,
    pub(crate) is_client: bool,
    pub(crate) suite: Option<Suite>,
    pub(crate) alpn: Option<Vec<u8>>,
    pub(crate) server_name: Option<String>,
    pub(crate) peer_certificates: Vec<Vec<u8>>,
    pub(crate) group: u16,
    /// A change_cipher_spec is still to be sent before the first protected record, for
    /// middlebox compatibility (RFC 8446, D.4).
    pub(crate) ccs_pending: bool,
    /// After `split`, the writer half that this reader half sends alerts and KeyUpdates by.
    shared: Option<Arc<Mutex<WriteHalf>>>,
}

/// The sending side of a split connection.
struct WriteHalf {
    io: TcpStream,
    keys: Option<TrafficKeys>,
    closed: bool,
}

/// Records of `kind` holding `data`, appended to `out`: protected if there are keys.
fn encode_records(out: &mut Vec<u8>, mut keys: Option<&mut TrafficKeys>, kind: u8, data: &[u8]) {
    let chunks: Vec<&[u8]> = if data.is_empty() { vec![data] } else { data.chunks(MAX_PLAINTEXT).collect() };
    for chunk in chunks {
        match keys.as_mut() {
            None => {
                out.push(kind);
                out.extend_from_slice(&[3, 3]);
                out.extend_from_slice(&(chunk.len() as u16).to_be_bytes());
                out.extend_from_slice(chunk);
            }
            Some(keys) => {
                let mut inner = Vec::with_capacity(chunk.len() + 1);
                inner.extend_from_slice(chunk);
                inner.push(kind);
                let length = inner.len() + 16;
                let header = [APPLICATION_DATA, 3, 3, (length >> 8) as u8, length as u8];
                let nonce = keys.nonce();
                let sealed = keys.aead.seal(&nonce, &header, &inner);
                keys.sequence += 1;
                out.extend_from_slice(&header);
                out.extend_from_slice(&sealed);
            }
        }
    }
}

impl<S: Read + Write> TlsStream<S> {
    pub(crate) fn new(io: S, is_client: bool) -> TlsStream<S> {
        TlsStream {
            io,
            read_keys: None,
            write_keys: None,
            incoming: Vec::new(),
            handshake: Vec::new(),
            plaintext: Vec::new(),
            plain_at: 0,
            handshaking: true,
            read_closed: false,
            write_closed: false,
            failed: None,
            is_client,
            suite: None,
            alpn: None,
            server_name: None,
            peer_certificates: Vec::new(),
            group: 0,
            ccs_pending: is_client,
            shared: None,
        }
    }

    /// The negotiated application protocol (ALPN), if any.
    pub fn alpn(&self) -> Option<&[u8]> {
        self.alpn.as_deref()
    }

    /// The name the client asked for (SNI), on a server; the name connected to, on a client.
    pub fn server_name(&self) -> Option<&str> {
        self.server_name.as_deref()
    }

    pub fn cipher_suite(&self) -> Option<&'static str> {
        self.suite.as_ref().map(|s| s.name())
    }

    /// The key exchange group: 0x001d for x25519, 0x0017 for secp256r1.
    pub fn group(&self) -> u16 {
        self.group
    }

    /// The peer's certificate chain, DER, leaf first.
    pub fn peer_certificates(&self) -> &[Vec<u8>] {
        &self.peer_certificates
    }

    pub fn get_ref(&self) -> &S {
        &self.io
    }

    pub fn get_mut(&mut self) -> &mut S {
        &mut self.io
    }

    /// Bytes from the peer that have arrived but aren't yet read as records, for tests.
    pub fn buffered(&self) -> usize {
        self.incoming.len()
    }

    /// Fills `incoming` to at least `n` bytes.
    fn fill(&mut self, n: usize) -> Result<(), Error> {
        let mut chunk = [0u8; 16 * 1024 + 512];
        while self.incoming.len() < n {
            let got = match self.io.read(&mut chunk) {
                Ok(got) => got,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e.into()),
            };
            if got == 0 {
                if self.incoming.is_empty() && !self.handshaking && n > 0 {
                    // EOF between records, without close_notify: a truncation.
                    return Err(Error::Protocol(Alert::DecodeError, "connection closed without close_notify".to_string()));
                }
                return Err(Error::Protocol(Alert::DecodeError, "truncated record".to_string()));
            }
            self.incoming.extend_from_slice(&chunk[..got]);
        }
        Ok(())
    }

    /// The next record's content type and plaintext, decrypted if keys are set.
    pub(crate) fn read_record(&mut self) -> Result<(u8, Vec<u8>), Error> {
        loop {
            self.fill(5)?;
            let Some((kind, version, length)) = frame::record_header(&self.incoming) else {
                return Err(Error::Protocol(Alert::RecordOverflow, "record too long".to_string()));
            };
            if version >> 8 != 3 {
                return Err(Error::Protocol(Alert::DecodeError, "bad record version".to_string()));
            }
            self.fill(5 + length)?;
            let header: Vec<u8> = self.incoming[..5].to_vec();
            let body: Vec<u8> = self.incoming[5..5 + length].to_vec();
            self.incoming.drain(..5 + length);

            if kind == CHANGE_CIPHER_SPEC {
                // Sent for middlebox compatibility; ignored, but only during the handshake.
                if self.handshaking && body == [1] {
                    continue;
                }
                return Err(unexpected("change_cipher_spec"));
            }
            if kind == ALERT && self.handshaking && self.read_keys.is_some() && body.len() == 2 {
                // A peer that fails before it has our keys may alert in the clear.
                return Ok((kind, body));
            }
            let Some(keys) = self.read_keys.as_mut() else {
                if kind == APPLICATION_DATA {
                    return Err(unexpected("application data before keys"));
                }
                if body.len() > MAX_PLAINTEXT {
                    return Err(Error::Protocol(Alert::RecordOverflow, "plaintext record too long".to_string()));
                }
                if body.is_empty() && kind == HANDSHAKE {
                    return Err(unexpected("empty handshake record"));
                }
                return Ok((kind, body));
            };
            if kind != APPLICATION_DATA {
                return Err(unexpected("unprotected record after keys"));
            }
            let nonce = keys.nonce();
            let Some(mut inner) = keys.aead.open(&nonce, &header, &body) else {
                return Err(Error::Protocol(Alert::BadRecordMac, "record failed authentication".to_string()));
            };
            keys.sequence += 1;
            if inner.len() > MAX_PLAINTEXT + 1 {
                return Err(Error::Protocol(Alert::RecordOverflow, "plaintext record too long".to_string()));
            }
            while inner.last() == Some(&0) {
                inner.pop();
            }
            let Some(real) = inner.pop() else {
                return Err(unexpected("record with no content type"));
            };
            if real == HANDSHAKE && inner.is_empty() {
                return Err(unexpected("empty handshake record"));
            }
            if real != HANDSHAKE && real != ALERT && real != APPLICATION_DATA {
                return Err(unexpected("unknown content type"));
            }
            return Ok((real, inner));
        }
    }

    /// Handles an alert record: close_notify marks the end of the peer's data, and anything
    /// else ends the connection.
    fn alert(&mut self, body: &[u8]) -> Result<(), Error> {
        if body.len() != 2 {
            return Err(Error::Protocol(Alert::DecodeError, "bad alert".to_string()));
        }
        let alert = Alert::from_byte(body[1]);
        if alert == Alert::CloseNotify {
            self.read_closed = true;
            return Ok(());
        }
        if alert == Alert::UserCanceled {
            return Ok(());
        }
        Err(Error::PeerAlert(alert))
    }

    /// The next whole handshake message, with its header. During the handshake, nothing else
    /// may come; after it, the caller has seen a handshake record.
    pub(crate) fn next_handshake(&mut self) -> Result<Vec<u8>, Error> {
        loop {
            if self.handshake.len() >= 4 {
                let declared = (self.handshake[1] as usize) << 16 | (self.handshake[2] as usize) << 8 | self.handshake[3] as usize;
                if declared > MAX_HANDSHAKE {
                    return Err(Error::Protocol(Alert::DecodeError, "handshake message too long".to_string()));
                }
                if let Some((_, end)) = frame::handshake(&self.handshake) {
                    let message: Vec<u8> = self.handshake[..end].to_vec();
                    self.handshake.drain(..end);
                    return Ok(message);
                }
            }
            let (kind, body) = self.read_record()?;
            match kind {
                HANDSHAKE => self.handshake.extend_from_slice(&body),
                ALERT => {
                    self.alert(&body)?;
                    if self.read_closed {
                        return Err(Error::Protocol(Alert::UnexpectedMessage, "close_notify during the handshake".to_string()));
                    }
                }
                _ => return Err(unexpected("application data during the handshake")),
            }
        }
    }

    /// Keys may change only at a record boundary with no handshake bytes left over.
    pub(crate) fn check_boundary(&self) -> Result<(), Error> {
        if !self.handshake.is_empty() {
            return Err(unexpected("handshake data across a key change"));
        }
        Ok(())
    }

    /// Sends `data` as records of `kind`, protected if keys are set.
    pub(crate) fn write_records(&mut self, kind: u8, data: &[u8]) -> Result<(), Error> {
        let mut out = Vec::with_capacity(data.len() + 64);
        if kind == CHANGE_CIPHER_SPEC {
            self.ccs_pending = false;
            self.io.write_all(&[CHANGE_CIPHER_SPEC, 3, 3, 0, 1, 1])?;
            return Ok(());
        }
        if self.ccs_pending && self.write_keys.is_some() {
            self.ccs_pending = false;
            out.extend_from_slice(&[CHANGE_CIPHER_SPEC, 3, 3, 0, 1, 1]);
        }
        if let Some(shared) = &self.shared {
            // Split: the writer half holds the keys, and its socket.
            let mut w = shared.lock().unwrap();
            if w.closed {
                return Err(Error::Closed);
            }
            let w = &mut *w;
            encode_records(&mut out, w.keys.as_mut(), kind, data);
            w.io.write_all(&out)?;
            w.io.flush()?;
            return Ok(());
        }
        encode_records(&mut out, self.write_keys.as_mut(), kind, data);
        self.io.write_all(&out)?;
        self.io.flush()?;
        Ok(())
    }

    pub(crate) fn send_handshake(&mut self, message: &[u8]) -> Result<(), Error> {
        self.write_records(HANDSHAKE, message)
    }

    pub(crate) fn send_alert(&mut self, alert: Alert) {
        let level = if alert == Alert::CloseNotify || alert == Alert::UserCanceled { 1 } else { 2 };
        let _ = self.write_records(ALERT, &[level, alert.byte()]);
    }

    /// Records a fatal error, tells the peer, and returns it.
    pub(crate) fn fail(&mut self, e: Error) -> Error {
        if let Some(alert) = e.alert() {
            if !self.write_closed {
                self.send_alert(alert);
            }
        }
        self.write_closed = true;
        if let Some(shared) = &self.shared {
            shared.lock().unwrap().closed = true;
        }
        self.failed = Some(e.clone());
        e
    }

    /// A message after the handshake: KeyUpdate, or a NewSessionTicket (ignored, since there
    /// is no resumption).
    fn post_handshake(&mut self, message: &[u8]) -> Result<(), Error> {
        match message[0] {
            crate::client::NEW_SESSION_TICKET if self.is_client => Ok(()),
            crate::client::KEY_UPDATE => {
                if message.len() != 5 || message[4] > 1 {
                    return Err(Error::Protocol(Alert::DecodeError, "bad KeyUpdate".to_string()));
                }
                self.check_boundary()?;
                let next = self.read_keys.as_ref().map(|k| k.updated());
                self.read_keys = next;
                if message[4] == 1 && !self.write_closed {
                    self.update_write_keys(false)?;
                }
                Ok(())
            }
            _ => Err(unexpected("handshake message after the handshake")),
        }
    }

    /// Sends a KeyUpdate and moves to the next write keys.
    pub fn update_write_keys(&mut self, request_peer: bool) -> Result<(), Error> {
        let message = crate::codec::handshake_message(crate::client::KEY_UPDATE, &[request_peer as u8]);
        self.send_handshake(&message)?;
        if let Some(shared) = &self.shared {
            let mut w = shared.lock().unwrap();
            let next = w.keys.as_ref().map(|k| k.updated());
            w.keys = next;
            return Ok(());
        }
        let next = self.write_keys.as_ref().map(|k| k.updated());
        self.write_keys = next;
        Ok(())
    }

    /// Reads application data, handling what else comes. 0 means the peer closed.
    fn read_app(&mut self, buf: &mut [u8]) -> Result<usize, Error> {
        if let Some(e) = &self.failed {
            return Err(e.clone());
        }
        loop {
            if self.plain_at < self.plaintext.len() {
                let n = buf.len().min(self.plaintext.len() - self.plain_at);
                buf[..n].copy_from_slice(&self.plaintext[self.plain_at..self.plain_at + n]);
                self.plain_at += n;
                if self.plain_at == self.plaintext.len() {
                    self.plaintext.clear();
                    self.plain_at = 0;
                }
                return Ok(n);
            }
            if self.read_closed || buf.is_empty() {
                return Ok(0);
            }
            let (kind, body) = self.read_record()?;
            match kind {
                APPLICATION_DATA => {
                    if !self.handshake.is_empty() {
                        return Err(unexpected("application data inside a handshake message"));
                    }
                    self.plaintext = body;
                    self.plain_at = 0;
                }
                ALERT => self.alert(&body)?,
                _ => {
                    self.handshake.extend_from_slice(&body);
                    while self.handshake.len() >= 4 {
                        let Some((_, end)) = frame::handshake(&self.handshake) else {
                            break;
                        };
                        let message: Vec<u8> = self.handshake[..end].to_vec();
                        self.handshake.drain(..end);
                        self.post_handshake(&message)?;
                    }
                    if self.handshake.len() >= 4 {
                        let declared = (self.handshake[1] as usize) << 16 | (self.handshake[2] as usize) << 8 | self.handshake[3] as usize;
                        if declared > MAX_HANDSHAKE {
                            return Err(Error::Protocol(Alert::DecodeError, "handshake message too long".to_string()));
                        }
                    }
                }
            }
        }
    }

    fn write_app(&mut self, data: &[u8]) -> Result<usize, Error> {
        if let Some(e) = &self.failed {
            return Err(e.clone());
        }
        if self.write_closed {
            return Err(Error::Closed);
        }
        if self.write_keys.as_ref().map(|k| k.sequence >= UPDATE_AFTER).unwrap_or(false) {
            self.update_write_keys(false)?;
        }
        self.write_records(APPLICATION_DATA, data)?;
        Ok(data.len())
    }

    /// Sends close_notify. Reading may go on until the peer closes too.
    pub fn close(&mut self) -> io::Result<()> {
        if !self.write_closed && self.failed.is_none() {
            self.send_alert(Alert::CloseNotify);
            self.write_closed = true;
        }
        Ok(())
    }

    /// Sends raw bytes past the record layer, for tests of a peer's checks.
    pub fn write_raw(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.io.write_all(bytes)?;
        self.io.flush()
    }
}

/// The reading half of a split connection: it also answers KeyUpdates through the writer.
pub struct TlsReader(TlsStream<TcpStream>);

/// The writing half of a split connection.
pub struct TlsWriter {
    half: Arc<Mutex<WriteHalf>>,
}

impl TlsStream<TcpStream> {
    /// Splits an established connection into halves that two threads can use at once, one
    /// reading and one writing, as HTTP/2 does.
    pub fn split(mut self) -> io::Result<(TlsReader, TlsWriter)> {
        if self.handshaking || self.shared.is_some() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "split before the handshake ended, or twice".to_string()));
        }
        let io = self.io.try_clone()?;
        let half = Arc::new(Mutex::new(WriteHalf { io, keys: self.write_keys.take(), closed: self.write_closed }));
        self.shared = Some(half.clone());
        Ok((TlsReader(self), TlsWriter { half }))
    }
}

impl TlsReader {
    pub fn stream(&self) -> &TlsStream<TcpStream> {
        &self.0
    }
}

impl Read for TlsReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.0.read(buf)
    }
}

impl TlsWriter {
    /// Sends close_notify, then shuts the socket both ways, so that a read on the other half
    /// returns.
    pub fn close(&mut self) {
        let mut w = self.half.lock().unwrap();
        if !w.closed {
            let mut out = Vec::new();
            encode_records(&mut out, w.keys.as_mut(), ALERT, &[1, Alert::CloseNotify.byte()]);
            let _ = w.io.write_all(&out);
            w.closed = true;
        }
        let _ = w.io.shutdown(std::net::Shutdown::Both);
    }

    /// Sends a KeyUpdate (asking the peer to update too, if `request_peer`), and moves on to
    /// the next keys.
    pub fn update_keys(&mut self, request_peer: bool) -> io::Result<()> {
        let mut w = self.half.lock().unwrap();
        let mut out = Vec::new();
        let message = crate::codec::handshake_message(crate::client::KEY_UPDATE, &[request_peer as u8]);
        encode_records(&mut out, w.keys.as_mut(), HANDSHAKE, &message);
        w.io.write_all(&out)?;
        let next = w.keys.as_ref().map(|k| k.updated());
        w.keys = next;
        Ok(())
    }
}

impl Write for TlsWriter {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if self.half.lock().unwrap().keys.as_ref().map(|k| k.sequence >= UPDATE_AFTER).unwrap_or(false) {
            self.update_keys(false)?;
        }
        let mut w = self.half.lock().unwrap();
        if w.closed {
            return Err(Error::Closed.into());
        }
        let mut out = Vec::with_capacity(data.len() + 64);
        encode_records(&mut out, w.keys.as_mut(), APPLICATION_DATA, data);
        w.io.write_all(&out)?;
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.half.lock().unwrap().io.flush()
    }
}

impl<S: Read + Write> Read for TlsStream<S> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self.read_app(buf) {
            Ok(n) => Ok(n),
            Err(e) => {
                let e = if self.failed.is_none() { self.fail(e) } else { e };
                Err(e.into())
            }
        }
    }
}

impl<S: Read + Write> Write for TlsStream<S> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        match self.write_app(data) {
            Ok(n) => Ok(n),
            Err(e) => {
                let e = if self.failed.is_none() { self.fail(e) } else { e };
                Err(e.into())
            }
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        self.io.flush()
    }
}
