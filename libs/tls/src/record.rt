use crate::codec::HANDSHAKE_HEADER_LENGTH;
use crate::error::{decode_error, unexpected_message, Alert, Error};
use crate::handshake::{key_update_message, Role, KEY_UPDATE, NEW_SESSION_TICKET};
use crate::suite::{Suite, TrafficKeys};
use std::io::{self, Read, Write};
use std::net::{Shutdown, TcpStream};
use std::sync::{Arc, Mutex};

pub const CHANGE_CIPHER_SPEC: u8 = 20;
pub const ALERT: u8 = 21;
pub const HANDSHAKE: u8 = 22;
pub const APPLICATION_DATA: u8 = 23;

pub const MAX_PLAINTEXT: usize = 1 << 14;
pub const MAX_HANDSHAKE_MESSAGE: usize = 1 << 18;
const KEY_UPDATE_AFTER_RECORDS: u64 = 1 << 24;
const RECORD_HEADER_LENGTH: usize = 5;
const LEGACY_RECORD_VERSION: [u8; 2] = [3, 3];
const LEGACY_RECORD_VERSION_MAJOR: u16 = 3;
const AEAD_TAG_LENGTH: usize = 16;
const READ_CHUNK_LENGTH: usize = MAX_PLAINTEXT + 512;
const COMPATIBILITY_CHANGE_CIPHER_SPEC: [u8; 6] = [CHANGE_CIPHER_SPEC, 3, 3, 0, 1, 1];
const WARNING: u8 = 1;
const FATAL: u8 = 2;

pub struct TlsStream<S> {
    pub(crate) transport: S,
    pub(crate) read_keys: Option<TrafficKeys>,
    pub(crate) write_keys: Option<TrafficKeys>,
    received: Vec<u8>,
    pending_handshake_bytes: Vec<u8>,
    application_data: Vec<u8>,
    application_data_read: usize,
    pub(crate) is_handshaking: bool,
    is_read_closed: bool,
    is_write_closed: bool,
    pub(crate) fatal_error: Option<Error>,
    role: Role,
    pub(crate) suite: Option<Suite>,
    pub(crate) alpn: Option<Vec<u8>>,
    pub(crate) server_name: Option<String>,
    pub(crate) peer_certificates: Vec<Vec<u8>>,
    pub(crate) key_exchange_group: u16,
    pub(crate) is_change_cipher_spec_pending: bool,
    pub(crate) may_receive_change_cipher_spec: bool,
    split_writer: Option<Arc<Mutex<SplitWriter>>>,
}

struct SplitWriter {
    socket: TcpStream,
    keys: Option<TrafficKeys>,
    is_closed: bool,
}

impl SplitWriter {
    fn send(&mut self, content_type: u8, data: &[u8]) -> Result<(), Error> {
        if self.is_closed {
            return Err(Error::Closed);
        }
        let mut output = Vec::with_capacity(data.len() + 64);
        seal_records(&mut output, self.keys.as_mut(), content_type, data);
        self.socket.write_all(&output)?;
        Ok(())
    }

    fn send_key_update(&mut self, request_peer_update: bool) -> Result<(), Error> {
        self.send(HANDSHAKE, &key_update_message(request_peer_update))?;
        self.keys = self.keys.as_ref().map(TrafficKeys::next_generation);
        Ok(())
    }

    fn is_due_for_key_update(&self) -> bool {
        is_due_for_key_update(self.keys.as_ref())
    }
}

fn is_due_for_key_update(keys: Option<&TrafficKeys>) -> bool {
    keys.is_some_and(|keys| keys.sequence >= KEY_UPDATE_AFTER_RECORDS)
}

fn seal_records(output: &mut Vec<u8>, mut keys: Option<&mut TrafficKeys>, content_type: u8, data: &[u8]) {
    let fragments: Vec<&[u8]> = if data.is_empty() { vec![data] } else { data.chunks(MAX_PLAINTEXT).collect() };
    for fragment in fragments {
        match keys.as_mut() {
            None => {
                output.push(content_type);
                output.extend_from_slice(&LEGACY_RECORD_VERSION);
                output.extend_from_slice(&(fragment.len() as u16).to_be_bytes());
                output.extend_from_slice(fragment);
            }
            Some(keys) => {
                let mut inner_plaintext = Vec::with_capacity(fragment.len() + 1);
                inner_plaintext.extend_from_slice(fragment);
                inner_plaintext.push(content_type);
                let length = (inner_plaintext.len() + AEAD_TAG_LENGTH) as u16;
                let [length_high, length_low] = length.to_be_bytes();
                let header = [APPLICATION_DATA, LEGACY_RECORD_VERSION[0], LEGACY_RECORD_VERSION[1], length_high, length_low];
                let sealed = keys.seal(&header, &inner_plaintext);
                output.extend_from_slice(&header);
                output.extend_from_slice(&sealed);
            }
        }
    }
}

fn alert_record_body(alert: Alert) -> [u8; 2] {
    [if alert.is_warning() { WARNING } else { FATAL }, alert.byte()]
}

impl<S: Read + Write> TlsStream<S> {
    pub(crate) fn new(transport: S, role: Role) -> TlsStream<S> {
        TlsStream {
            transport,
            read_keys: None,
            write_keys: None,
            received: Vec::new(),
            pending_handshake_bytes: Vec::new(),
            application_data: Vec::new(),
            application_data_read: 0,
            is_handshaking: true,
            is_read_closed: false,
            is_write_closed: false,
            fatal_error: None,
            role,
            suite: None,
            alpn: None,
            server_name: None,
            peer_certificates: Vec::new(),
            key_exchange_group: 0,
            is_change_cipher_spec_pending: role == Role::Client,
            may_receive_change_cipher_spec: role == Role::Client,
            split_writer: None,
        }
    }

    pub fn alpn(&self) -> Option<&[u8]> {
        self.alpn.as_deref()
    }

    pub fn server_name(&self) -> Option<&str> {
        self.server_name.as_deref()
    }

    pub fn cipher_suite(&self) -> Option<&'static str> {
        self.suite.map(|suite| suite.name)
    }

    pub fn key_exchange_group(&self) -> u16 {
        self.key_exchange_group
    }

    pub fn peer_certificates(&self) -> &[Vec<u8>] {
        &self.peer_certificates
    }

    pub fn get_ref(&self) -> &S {
        &self.transport
    }

    fn receive_at_least(&mut self, wanted: usize) -> Result<(), Error> {
        let mut chunk = [0u8; READ_CHUNK_LENGTH];
        while self.received.len() < wanted {
            let count = match self.transport.read(&mut chunk) {
                Ok(count) => count,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(error.into()),
            };
            if count == 0 {
                let is_truncation_between_records = self.received.is_empty() && !self.is_handshaking && wanted > 0;
                if is_truncation_between_records {
                    return Err(decode_error("connection closed without close_notify"));
                }
                return Err(decode_error("truncated record"));
            }
            self.received.extend_from_slice(&chunk[..count]);
        }
        Ok(())
    }

    pub(crate) fn read_record(&mut self) -> Result<(u8, Vec<u8>), Error> {
        loop {
            self.receive_at_least(RECORD_HEADER_LENGTH)?;
            let Some((content_type, version, length)) = frame::record_header(&self.received) else {
                return Err(Error::protocol(Alert::RecordOverflow, "record too long"));
            };
            if version >> 8 != LEGACY_RECORD_VERSION_MAJOR {
                return Err(decode_error("bad record version"));
            }
            self.receive_at_least(RECORD_HEADER_LENGTH + length)?;
            let record: Vec<u8> = self.received.drain(..RECORD_HEADER_LENGTH + length).collect();
            let (header, body) = record.split_at(RECORD_HEADER_LENGTH);

            if content_type == CHANGE_CIPHER_SPEC {
                if self.is_handshaking && self.may_receive_change_cipher_spec && body == [1] {
                    continue;
                }
                return Err(unexpected_message("change_cipher_spec"));
            }
            let is_plaintext_alert_from_failing_peer = content_type == ALERT && self.is_handshaking && self.read_keys.is_some() && body.len() == 2;
            if is_plaintext_alert_from_failing_peer {
                return Ok((content_type, body.to_vec()));
            }
            let Some(keys) = self.read_keys.as_mut() else {
                return plaintext_record(content_type, body);
            };
            if content_type != APPLICATION_DATA {
                return Err(unexpected_message("unprotected record after keys"));
            }
            let Some(inner_plaintext) = keys.open(header, body) else {
                return Err(Error::protocol(Alert::BadRecordMac, "record failed authentication"));
            };
            return unpad_inner_plaintext(inner_plaintext);
        }
    }

    fn handle_alert(&mut self, body: &[u8]) -> Result<(), Error> {
        let [_level, description] = body else {
            return Err(decode_error("bad alert"));
        };
        match Alert::from_byte(*description) {
            Alert::CloseNotify => {
                self.is_read_closed = true;
                Ok(())
            }
            Alert::UserCanceled => Ok(()),
            alert => Err(Error::PeerAlert(alert)),
        }
    }

    fn take_handshake_message(&mut self) -> Result<Option<Vec<u8>>, Error> {
        let Some(header) = self.pending_handshake_bytes.get(..HANDSHAKE_HEADER_LENGTH) else {
            return Ok(None);
        };
        let declared_length = (header[1] as usize) << 16 | (header[2] as usize) << 8 | header[3] as usize;
        if declared_length > MAX_HANDSHAKE_MESSAGE {
            return Err(decode_error("handshake message too long"));
        }
        let Some((_, end)) = frame::handshake(&self.pending_handshake_bytes) else {
            return Ok(None);
        };
        Ok(Some(self.pending_handshake_bytes.drain(..end).collect()))
    }

    pub(crate) fn next_handshake_message(&mut self) -> Result<Vec<u8>, Error> {
        loop {
            if let Some(message) = self.take_handshake_message()? {
                return Ok(message);
            }
            let (content_type, body) = self.read_record()?;
            match content_type {
                HANDSHAKE => self.pending_handshake_bytes.extend_from_slice(&body),
                ALERT => {
                    self.handle_alert(&body)?;
                    if self.is_read_closed {
                        return Err(unexpected_message("close_notify during the handshake"));
                    }
                }
                _ => return Err(unexpected_message("application data during the handshake")),
            }
        }
    }

    pub(crate) fn peek_handshake_message_type(&mut self) -> Result<u8, Error> {
        let mut unread = self.next_handshake_message()?;
        let message_type = unread[0];
        unread.extend_from_slice(&self.pending_handshake_bytes);
        self.pending_handshake_bytes = unread;
        Ok(message_type)
    }

    pub(crate) fn expect_handshake_message(&mut self, message_type: u8, expected: &str) -> Result<Vec<u8>, Error> {
        let message = self.next_handshake_message()?;
        if message[0] != message_type {
            return Err(unexpected_message(&format!("expected {expected}")));
        }
        Ok(message)
    }

    pub(crate) fn check_key_change_boundary(&self) -> Result<(), Error> {
        if !self.pending_handshake_bytes.is_empty() {
            return Err(unexpected_message("handshake data across a key change"));
        }
        Ok(())
    }

    pub(crate) fn send_compatibility_change_cipher_spec(&mut self) -> Result<(), Error> {
        self.is_change_cipher_spec_pending = false;
        self.transport.write_all(&COMPATIBILITY_CHANGE_CIPHER_SPEC)?;
        Ok(())
    }

    fn send(&mut self, content_type: u8, data: &[u8]) -> Result<(), Error> {
        if let Some(writer) = &self.split_writer {
            return writer.lock().unwrap().send(content_type, data);
        }
        let mut output = Vec::with_capacity(data.len() + 64);
        if self.is_change_cipher_spec_pending && self.write_keys.is_some() {
            self.is_change_cipher_spec_pending = false;
            output.extend_from_slice(&COMPATIBILITY_CHANGE_CIPHER_SPEC);
        }
        seal_records(&mut output, self.write_keys.as_mut(), content_type, data);
        self.transport.write_all(&output)?;
        self.transport.flush()?;
        Ok(())
    }

    pub(crate) fn send_handshake(&mut self, message: &[u8]) -> Result<(), Error> {
        self.send(HANDSHAKE, message)
    }

    fn send_alert(&mut self, alert: Alert) {
        let _ = self.send(ALERT, &alert_record_body(alert));
    }

    pub(crate) fn fail(&mut self, error: Error) -> Error {
        if let Some(alert) = error.alert_to_send() {
            if !self.is_write_closed {
                self.send_alert(alert);
            }
        }
        self.is_write_closed = true;
        if let Some(writer) = &self.split_writer {
            writer.lock().unwrap().is_closed = true;
        }
        self.fatal_error = Some(error.clone());
        error
    }

    fn fail_once(&mut self, error: Error) -> io::Error {
        let error = if self.fatal_error.is_none() { self.fail(error) } else { error };
        error.into()
    }

    fn handle_post_handshake_message(&mut self, message: &[u8]) -> Result<(), Error> {
        match message[0] {
            NEW_SESSION_TICKET if self.role == Role::Client => Ok(()),
            KEY_UPDATE => {
                let [_, _, _, _, request] = message else {
                    return Err(decode_error("bad KeyUpdate"));
                };
                if *request > 1 {
                    return Err(decode_error("bad KeyUpdate"));
                }
                self.check_key_change_boundary()?;
                self.read_keys = self.read_keys.as_ref().map(TrafficKeys::next_generation);
                let is_peer_requesting_update = *request == 1;
                if is_peer_requesting_update && !self.is_write_closed {
                    self.update_write_keys(false)?;
                }
                Ok(())
            }
            _ => Err(unexpected_message("handshake message after the handshake")),
        }
    }

    pub fn update_write_keys(&mut self, request_peer_update: bool) -> Result<(), Error> {
        if let Some(writer) = &self.split_writer {
            return writer.lock().unwrap().send_key_update(request_peer_update);
        }
        self.send_handshake(&key_update_message(request_peer_update))?;
        self.write_keys = self.write_keys.as_ref().map(TrafficKeys::next_generation);
        Ok(())
    }

    fn take_application_data(&mut self, buffer: &mut [u8]) -> usize {
        let count = buffer.len().min(self.application_data.len() - self.application_data_read);
        buffer[..count].copy_from_slice(&self.application_data[self.application_data_read..self.application_data_read + count]);
        self.application_data_read += count;
        if self.application_data_read == self.application_data.len() {
            self.application_data.clear();
            self.application_data_read = 0;
        }
        count
    }

    fn read_application_data(&mut self, buffer: &mut [u8]) -> Result<usize, Error> {
        if let Some(error) = &self.fatal_error {
            return Err(error.clone());
        }
        loop {
            if self.application_data_read < self.application_data.len() {
                return Ok(self.take_application_data(buffer));
            }
            if self.is_read_closed || buffer.is_empty() {
                return Ok(0);
            }
            let (content_type, body) = self.read_record()?;
            match content_type {
                APPLICATION_DATA => {
                    if !self.pending_handshake_bytes.is_empty() {
                        return Err(unexpected_message("application data inside a handshake message"));
                    }
                    self.application_data = body;
                    self.application_data_read = 0;
                }
                ALERT => self.handle_alert(&body)?,
                _ => {
                    self.pending_handshake_bytes.extend_from_slice(&body);
                    while let Some(message) = self.take_handshake_message()? {
                        self.handle_post_handshake_message(&message)?;
                    }
                }
            }
        }
    }

    fn write_application_data(&mut self, data: &[u8]) -> Result<usize, Error> {
        if let Some(error) = &self.fatal_error {
            return Err(error.clone());
        }
        if self.is_write_closed {
            return Err(Error::Closed);
        }
        if is_due_for_key_update(self.write_keys.as_ref()) {
            self.update_write_keys(false)?;
        }
        self.send(APPLICATION_DATA, data)?;
        Ok(data.len())
    }

    pub fn close(&mut self) -> io::Result<()> {
        if !self.is_write_closed && self.fatal_error.is_none() {
            self.send_alert(Alert::CloseNotify);
            self.is_write_closed = true;
        }
        Ok(())
    }
}

fn plaintext_record(content_type: u8, body: &[u8]) -> Result<(u8, Vec<u8>), Error> {
    match content_type {
        HANDSHAKE | ALERT => {}
        APPLICATION_DATA => return Err(unexpected_message("application data before keys")),
        _ => return Err(unexpected_message("unknown content type")),
    }
    if body.len() > MAX_PLAINTEXT {
        return Err(Error::protocol(Alert::RecordOverflow, "plaintext record too long"));
    }
    if body.is_empty() && content_type == HANDSHAKE {
        return Err(unexpected_message("empty handshake record"));
    }
    Ok((content_type, body.to_vec()))
}

fn unpad_inner_plaintext(mut inner_plaintext: Vec<u8>) -> Result<(u8, Vec<u8>), Error> {
    if inner_plaintext.len() > MAX_PLAINTEXT + 1 {
        return Err(Error::protocol(Alert::RecordOverflow, "plaintext record too long"));
    }
    while inner_plaintext.last() == Some(&0) {
        inner_plaintext.pop();
    }
    let Some(content_type) = inner_plaintext.pop() else {
        return Err(unexpected_message("record with no content type"));
    };
    if content_type == HANDSHAKE && inner_plaintext.is_empty() {
        return Err(unexpected_message("empty handshake record"));
    }
    if content_type != HANDSHAKE && content_type != ALERT && content_type != APPLICATION_DATA {
        return Err(unexpected_message("unknown content type"));
    }
    Ok((content_type, inner_plaintext))
}

pub struct TlsReader(TlsStream<TcpStream>);

pub struct TlsWriter {
    shared: Arc<Mutex<SplitWriter>>,
}

impl TlsStream<TcpStream> {
    pub fn split(mut self) -> io::Result<(TlsReader, TlsWriter)> {
        if self.is_handshaking || self.split_writer.is_some() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "split before the handshake ended, or twice".to_string()));
        }
        let socket = self.transport.try_clone()?;
        let shared = Arc::new(Mutex::new(SplitWriter { socket, keys: self.write_keys.take(), is_closed: self.is_write_closed }));
        self.split_writer = Some(shared.clone());
        Ok((TlsReader(self), TlsWriter { shared }))
    }
}

impl Read for TlsReader {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.0.read(buffer)
    }
}

impl TlsWriter {
    pub fn close(&mut self) {
        let mut writer = self.shared.lock().unwrap();
        if !writer.is_closed {
            let _ = writer.send(ALERT, &alert_record_body(Alert::CloseNotify));
            writer.is_closed = true;
        }
        let _ = writer.socket.shutdown(Shutdown::Both);
    }

    pub fn update_keys(&mut self, request_peer_update: bool) -> io::Result<()> {
        Ok(self.shared.lock().unwrap().send_key_update(request_peer_update)?)
    }
}

impl Write for TlsWriter {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        let mut writer = self.shared.lock().unwrap();
        if writer.is_due_for_key_update() {
            writer.send_key_update(false)?;
        }
        writer.send(APPLICATION_DATA, data)?;
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.shared.lock().unwrap().socket.flush()
    }
}

impl<S: Read + Write> Read for TlsStream<S> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.read_application_data(buffer).map_err(|error| self.fail_once(error))
    }
}

impl<S: Read + Write> Write for TlsStream<S> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.write_application_data(data).map_err(|error| self.fail_once(error))
    }

    fn flush(&mut self) -> io::Result<()> {
        self.transport.flush()
    }
}
