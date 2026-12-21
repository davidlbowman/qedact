//! One connection: the preface, its frames, flow control both ways, and its streams' lifecycle.

use std::collections::BTreeMap;
use std::io::{self, ErrorKind, Read, Write};
use std::sync::mpsc::{sync_channel, Receiver, RecvTimeoutError, SyncSender};
use std::time::{Duration, Instant};

use crate::frame::{self, Head};
use crate::hpack::{self, Decoder};
use crate::{Handler, Limits, Refusal, Request, Response, Transport};

/// The dynamic table we let a client's encoder use.
const TABLE_SIZE: usize = 4096;
/// The most the connection's receive window is opened to.
const CONNECTION_WINDOW: i64 = 16 << 20;
/// Bytes read from the transport at a time.
const READ_SIZE: usize = 64 * 1024;
/// Events that may wait for the connection's thread. A full queue stops the reader, so a fast
/// peer can't outrun the connection.
const QUEUE: usize = 64;

/// A fault that closes the connection, with its GOAWAY code.
struct Fatal(u32, &'static str);

/// What the connection's thread waits for: bytes from the reader, or a handler's answer.
enum Event {
    Read(Vec<u8>),
    /// The peer closed its side, or reading failed.
    Closed,
    Answer(u32, Response),
}

/// A response being sent, as far as flow control has let it go.
struct Sending {
    data: Vec<u8>,
    at: usize,
    trailers: Vec<(String, String)>,
}

struct Stream {
    /// The request as read so far, until it is handed to the handler.
    request: Option<Request>,
    /// Body bytes counted against the connection's buffer.
    buffered: usize,
    recv_window: i64,
    send_window: i64,
    /// The peer has ended its side.
    remote_closed: bool,
    /// The handler has the request.
    running: bool,
    /// The stream was reset or refused: its data is dropped, and so is the handler's answer.
    discard: bool,
    sending: Option<Sending>,
}

/// Reads `conn` as an HTTP/2 connection from its preface on and answers its requests with
/// `handler`, until the peer closes it, it fails, or it is idle for `idle`. Returns once every
/// handler it started has finished.
///
/// A thread reads the transport and queues what it reads. This thread waits on that queue and on
/// the handlers' answers, so neither waits on the other, and it alone writes.
pub fn serve_connection<T: Transport, H: Handler>(conn: T, limits: Limits, idle: Duration, handler: &H) -> io::Result<()> {
    let (reader, writer) = conn.split()?;
    let mut writer = writer;
    let (tx, rx) = sync_channel::<Event>(QUEUE);
    let mut c = Conn::new(limits);
    std::thread::scope(|scope| {
        let reading = tx.clone();
        scope.spawn(move || read_all(reader, reading));
        let mut result = c.start(&mut writer);
        if result.is_err() {
            c.over = true;
        }
        let mut reader_done = false;
        while result.is_ok() && !c.done() {
            for (id, request) in c.ready.drain(..) {
                let tx = tx.clone();
                scope.spawn(move || {
                    let response = handler.handle(request);
                    let _ = tx.send(Event::Answer(id, response));
                });
            }
            let wait = c.wait(idle);
            let event = match rx.recv_timeout(wait) {
                Ok(e) => Some(e),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => break,
            };
            let mut next = event;
            // Take whatever else is queued before writing, so answers go out together.
            loop {
                match next {
                    Some(Event::Read(bytes)) => c.input(&bytes, handler),
                    Some(Event::Closed) => {
                        reader_done = true;
                        c.over = true;
                    }
                    Some(Event::Answer(id, response)) => {
                        c.running -= 1;
                        if !c.over {
                            c.answer(id, response);
                        }
                    }
                    None => c.check_idle(idle),
                }
                next = match rx.try_recv() {
                    Ok(e) => Some(e),
                    Err(_) => break,
                };
            }
            result = c.flush(&mut writer);
        }
        // Wake the reader, and wait out it and the handlers, whose answers are dropped.
        let _ = c.flush(&mut writer);
        T::close(&mut writer);
        while !reader_done || c.running > 0 {
            match rx.recv() {
                Ok(Event::Closed) => reader_done = true,
                Ok(Event::Answer(_, _)) => c.running -= 1,
                Ok(Event::Read(_)) => {}
                Err(_) => break,
            }
        }
        result
    })
}

/// Reads until the peer closes or reading fails. Timeouts, which a socket may have for a
/// handshake's sake, are waited out: the connection's thread decides when it is idle.
fn read_all<R: Read>(reader: R, tx: SyncSender<Event>) {
    let mut reader = reader;
    loop {
        let mut buffer = vec![0u8; READ_SIZE];
        match reader.read(&mut buffer) {
            Ok(0) => break,
            Ok(n) => {
                buffer.truncate(n);
                if tx.send(Event::Read(buffer)).is_err() {
                    return;
                }
            }
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted) => {}
            Err(_) => break,
        }
    }
    let _ = tx.send(Event::Closed);
}

struct Conn {
    limits: Limits,
    input: Vec<u8>,
    /// How much of `input` has been taken.
    used: usize,
    out: Vec<u8>,
    decoder: Decoder,
    streams: BTreeMap<u32, Stream>,
    /// Requests ready for the handler.
    ready: Vec<(u32, Request)>,
    /// Handlers running.
    running: usize,
    last_stream: u32,
    /// A header block in progress: its stream, its bytes so far, and whether it ends the stream.
    continuing: Option<(u32, Vec<u8>, bool)>,
    started: bool,
    /// No new streams are taken: GOAWAY was sent or received.
    closing: bool,
    /// Done reading: a fatal error, idleness, or the peer closed.
    over: bool,
    conn_recv_window: i64,
    conn_send_window: i64,
    peer_initial_window: i64,
    peer_max_frame: usize,
    buffered: usize,
    last_heard: Instant,
}

impl Conn {
    fn new(limits: Limits) -> Conn {
        let mut limits = limits;
        limits.max_frame = limits.max_frame.clamp(frame::DEFAULT_FRAME, frame::LARGEST_FRAME);
        limits.stream_window = limits.stream_window.clamp(frame::DEFAULT_WINDOW as u32, frame::MAX_WINDOW as u32);
        limits.connection_buffer = limits.connection_buffer.max(limits.max_body.saturating_add(limits.stream_window as usize));
        limits.max_streams = limits.max_streams.max(1);
        Conn {
            limits,
            input: Vec::new(),
            used: 0,
            out: Vec::new(),
            decoder: Decoder::new(TABLE_SIZE),
            streams: BTreeMap::new(),
            ready: Vec::new(),
            running: 0,
            last_stream: 0,
            continuing: None,
            started: false,
            closing: false,
            over: false,
            conn_recv_window: frame::DEFAULT_WINDOW,
            conn_send_window: frame::DEFAULT_WINDOW,
            peer_initial_window: frame::DEFAULT_WINDOW,
            peer_max_frame: frame::DEFAULT_FRAME,
            buffered: 0,
            last_heard: Instant::now(),
        }
    }

    /// Our SETTINGS, and the connection's window opened.
    fn start<W: Write>(&mut self, writer: &mut W) -> io::Result<()> {
        let mut settings = vec![
            (frame::ENABLE_PUSH, 0),
            (frame::MAX_CONCURRENT_STREAMS, self.limits.max_streams),
            (frame::INITIAL_WINDOW_SIZE, self.limits.stream_window),
            (frame::MAX_HEADER_LIST_SIZE, self.limits.max_header_list.min(u32::MAX as usize) as u32),
        ];
        if self.limits.max_frame != frame::DEFAULT_FRAME {
            settings.push((frame::MAX_FRAME_SIZE, self.limits.max_frame as u32));
        }
        frame::settings(&mut self.out, &settings);
        self.top_up();
        self.flush(writer)
    }

    fn flush<W: Write>(&mut self, writer: &mut W) -> io::Result<()> {
        if self.out.is_empty() {
            return Ok(());
        }
        let result = writer.write_all(&self.out).and_then(|_| writer.flush());
        self.out.clear();
        result
    }

    /// Whether the connection is through: nothing more is read and no handler runs, or GOAWAY
    /// has gone either way and every stream is done.
    fn done(&self) -> bool {
        (self.over || self.closing && self.streams.is_empty()) && self.running == 0 && self.ready.is_empty()
    }

    /// How long to wait for the next event before checking for idleness.
    fn wait(&self, idle: Duration) -> Duration {
        idle.saturating_sub(self.last_heard.elapsed()).max(Duration::from_millis(10))
    }

    /// Closes the connection with GOAWAY if the peer has sent nothing for `idle` and nothing is
    /// in progress.
    fn check_idle(&mut self, idle: Duration) {
        let busy = self.running > 0 || self.streams.values().any(|s| s.running || s.sending.is_some());
        if !busy && !self.over && self.last_heard.elapsed() >= idle {
            frame::goaway(&mut self.out, self.last_stream, frame::NO_ERROR, "idle");
            self.over = true;
            self.closing = true;
        }
    }

    /// Bytes from the peer.
    fn input<H: Handler>(&mut self, bytes: &[u8], handler: &H) {
        if self.over {
            return;
        }
        self.last_heard = Instant::now();
        if self.used > 0 && self.used == self.input.len() {
            self.input.clear();
            self.used = 0;
        } else if self.used > READ_SIZE {
            self.input.drain(..self.used);
            self.used = 0;
        }
        self.input.extend_from_slice(bytes);
        if let Err(Fatal(code, why)) = self.frames(handler) {
            frame::goaway(&mut self.out, self.last_stream, code, why);
            self.over = true;
            self.closing = true;
        }
    }

    /// Handles every whole frame read.
    fn frames<H: Handler>(&mut self, handler: &H) -> Result<(), Fatal> {
        if !self.started {
            let have = self.input.len() - self.used;
            let n = have.min(frame::PREFACE.len());
            if self.input[self.used..self.used + n] != frame::PREFACE[..n] {
                return Err(Fatal(frame::PROTOCOL_ERROR, "not the HTTP/2 preface"));
            }
            if have < frame::PREFACE.len() + 9 {
                return Ok(());
            }
            let head = Head::parse(&self.input[self.used + frame::PREFACE.len()..]);
            if head.kind != frame::SETTINGS || head.has(frame::ACK) {
                return Err(Fatal(frame::PROTOCOL_ERROR, "the preface must be followed by SETTINGS"));
            }
            self.used += frame::PREFACE.len();
            self.started = true;
        }
        loop {
            let have = self.input.len() - self.used;
            if have < 9 {
                return Ok(());
            }
            let head = Head::parse(&self.input[self.used..]);
            if head.len > self.limits.max_frame {
                return Err(Fatal(frame::FRAME_SIZE_ERROR, "frame larger than SETTINGS_MAX_FRAME_SIZE"));
            }
            if have < 9 + head.len {
                return Ok(());
            }
            let start = self.used + 9;
            let payload = self.input[start..start + head.len].to_vec();
            self.used = start + head.len;
            self.frame(head, &payload, handler)?;
            if self.over {
                return Ok(());
            }
        }
    }

    fn frame<H: Handler>(&mut self, head: Head, payload: &[u8], handler: &H) -> Result<(), Fatal> {
        if let Some((id, _, _)) = &self.continuing {
            if head.kind != frame::CONTINUATION || head.stream != *id {
                return Err(Fatal(frame::PROTOCOL_ERROR, "a header block was interrupted"));
            }
        }
        match head.kind {
            frame::DATA => self.data(head, payload, handler),
            frame::HEADERS => {
                if head.stream == 0 {
                    return Err(Fatal(frame::PROTOCOL_ERROR, "HEADERS on stream 0"));
                }
                let Some((from, to)) = frame::unpad(&head, payload) else {
                    return Err(Fatal(frame::PROTOCOL_ERROR, "bad padding"));
                };
                let mut from = from;
                if head.has(frame::PRIORITY_FLAG) {
                    if to < from + 5 {
                        return Err(Fatal(frame::FRAME_SIZE_ERROR, "HEADERS too short for its priority"));
                    }
                    from += 5;
                }
                let block = payload[from..to].to_vec();
                self.continuing = Some((head.stream, block, head.has(frame::END_STREAM)));
                if head.has(frame::END_HEADERS) {
                    self.end_headers(handler)?;
                } else {
                    self.check_block()?;
                }
                Ok(())
            }
            frame::CONTINUATION => {
                let Some((_, block, _)) = &mut self.continuing else {
                    return Err(Fatal(frame::PROTOCOL_ERROR, "CONTINUATION without HEADERS"));
                };
                block.extend_from_slice(payload);
                if head.has(frame::END_HEADERS) {
                    self.end_headers(handler)
                } else {
                    self.check_block()
                }
            }
            frame::PRIORITY => {
                if head.stream == 0 {
                    return Err(Fatal(frame::PROTOCOL_ERROR, "PRIORITY on stream 0"));
                }
                if head.len != 5 {
                    self.reset(head.stream, frame::FRAME_SIZE_ERROR);
                }
                Ok(())
            }
            frame::RST_STREAM => {
                if head.stream == 0 {
                    return Err(Fatal(frame::PROTOCOL_ERROR, "RST_STREAM on stream 0"));
                }
                if head.len != 4 {
                    return Err(Fatal(frame::FRAME_SIZE_ERROR, "RST_STREAM of the wrong size"));
                }
                if head.stream > self.last_stream {
                    return Err(Fatal(frame::PROTOCOL_ERROR, "RST_STREAM on an idle stream"));
                }
                self.drop_stream(head.stream);
                Ok(())
            }
            frame::SETTINGS => self.settings(head, payload),
            frame::PUSH_PROMISE => Err(Fatal(frame::PROTOCOL_ERROR, "a client may not push")),
            frame::PING => {
                if head.stream != 0 {
                    return Err(Fatal(frame::PROTOCOL_ERROR, "PING on a stream"));
                }
                if head.len != 8 {
                    return Err(Fatal(frame::FRAME_SIZE_ERROR, "PING of the wrong size"));
                }
                if !head.has(frame::ACK) {
                    frame::write(&mut self.out, frame::PING, frame::ACK, 0, payload);
                }
                Ok(())
            }
            frame::GOAWAY => {
                if head.stream != 0 {
                    return Err(Fatal(frame::PROTOCOL_ERROR, "GOAWAY on a stream"));
                }
                if !self.closing {
                    self.closing = true;
                    frame::goaway(&mut self.out, self.last_stream, frame::NO_ERROR, "");
                }
                Ok(())
            }
            frame::WINDOW_UPDATE => self.window_update(head, payload),
            // Unknown types are ignored (RFC 9113 4.1).
            _ => Ok(()),
        }
    }

    fn settings(&mut self, head: Head, payload: &[u8]) -> Result<(), Fatal> {
        if head.stream != 0 {
            return Err(Fatal(frame::PROTOCOL_ERROR, "SETTINGS on a stream"));
        }
        if head.has(frame::ACK) {
            if head.len != 0 {
                return Err(Fatal(frame::FRAME_SIZE_ERROR, "SETTINGS ACK with a payload"));
            }
            return Ok(());
        }
        if head.len % 6 != 0 {
            return Err(Fatal(frame::FRAME_SIZE_ERROR, "SETTINGS of the wrong size"));
        }
        let mut at = 0;
        while at + 6 <= payload.len() {
            let id = u16::from_be_bytes([payload[at], payload[at + 1]]);
            let value = u32::from_be_bytes([payload[at + 2], payload[at + 3], payload[at + 4], payload[at + 5]]);
            at += 6;
            match id {
                frame::ENABLE_PUSH if value > 1 => return Err(Fatal(frame::PROTOCOL_ERROR, "bad SETTINGS_ENABLE_PUSH")),
                frame::INITIAL_WINDOW_SIZE => {
                    if value as i64 > frame::MAX_WINDOW {
                        return Err(Fatal(frame::FLOW_CONTROL_ERROR, "SETTINGS_INITIAL_WINDOW_SIZE too large"));
                    }
                    let delta = value as i64 - self.peer_initial_window;
                    self.peer_initial_window = value as i64;
                    for s in self.streams.values_mut() {
                        s.send_window += delta;
                        if s.send_window > frame::MAX_WINDOW {
                            return Err(Fatal(frame::FLOW_CONTROL_ERROR, "a stream's window grew too large"));
                        }
                    }
                }
                frame::MAX_FRAME_SIZE => {
                    if (value as usize) < frame::DEFAULT_FRAME || value as usize > frame::LARGEST_FRAME {
                        return Err(Fatal(frame::PROTOCOL_ERROR, "bad SETTINGS_MAX_FRAME_SIZE"));
                    }
                    self.peer_max_frame = value as usize;
                }
                // The encoder never uses the dynamic table, so its size and the rest don't matter.
                _ => {}
            }
        }
        frame::write(&mut self.out, frame::SETTINGS, frame::ACK, 0, &[]);
        self.send_all();
        Ok(())
    }

    fn window_update(&mut self, head: Head, payload: &[u8]) -> Result<(), Fatal> {
        if head.len != 4 {
            return Err(Fatal(frame::FRAME_SIZE_ERROR, "WINDOW_UPDATE of the wrong size"));
        }
        let increment = (u32::from_be_bytes([payload[0], payload[1], payload[2], payload[3]]) & 0x7fff_ffff) as i64;
        if head.stream == 0 {
            if increment == 0 {
                return Err(Fatal(frame::PROTOCOL_ERROR, "WINDOW_UPDATE of 0"));
            }
            self.conn_send_window += increment;
            if self.conn_send_window > frame::MAX_WINDOW {
                return Err(Fatal(frame::FLOW_CONTROL_ERROR, "the connection's window grew too large"));
            }
            self.send_all();
            return Ok(());
        }
        if head.stream > self.last_stream {
            return Err(Fatal(frame::PROTOCOL_ERROR, "WINDOW_UPDATE on an idle stream"));
        }
        let mut fault = 0;
        if let Some(s) = self.streams.get_mut(&head.stream) {
            if increment == 0 {
                fault = frame::PROTOCOL_ERROR;
            } else {
                s.send_window += increment;
                if s.send_window > frame::MAX_WINDOW {
                    fault = frame::FLOW_CONTROL_ERROR;
                }
            }
        }
        if fault != 0 {
            self.reset(head.stream, fault);
        } else {
            self.send(head.stream);
        }
        Ok(())
    }

    /// A header block too large to buffer can't be decoded, so the connection can't go on.
    fn check_block(&self) -> Result<(), Fatal> {
        if let Some((_, block, _)) = &self.continuing {
            if block.len() > self.limits.max_header_list + 16 * 1024 {
                return Err(Fatal(frame::ENHANCE_YOUR_CALM, "header block too large"));
            }
        }
        Ok(())
    }

    fn end_headers<H: Handler>(&mut self, handler: &H) -> Result<(), Fatal> {
        self.check_block()?;
        let Some((id, block, end_stream)) = self.continuing.take() else {
            return Ok(());
        };
        let decoded = match self.decoder.decode(&block, self.limits.max_header_list) {
            Ok(b) => b,
            Err(hpack::Error(why)) => return Err(Fatal(frame::COMPRESSION_ERROR, why)),
        };
        if let Some(s) = self.streams.get_mut(&id) {
            // Trailers: they must end the stream, and are otherwise ignored.
            let fault = if s.remote_closed {
                frame::STREAM_CLOSED
            } else if !end_stream {
                frame::PROTOCOL_ERROR
            } else {
                s.remote_closed = true;
                0
            };
            if fault != 0 {
                self.reset(id, fault);
            } else {
                self.dispatch(id);
            }
            return Ok(());
        }
        if id <= self.last_stream {
            if id % 2 == 0 {
                return Err(Fatal(frame::PROTOCOL_ERROR, "HEADERS on a server stream"));
            }
            frame::rst_stream(&mut self.out, id, frame::STREAM_CLOSED);
            return Ok(());
        }
        if id % 2 == 0 {
            return Err(Fatal(frame::PROTOCOL_ERROR, "a client stream's id must be odd"));
        }
        self.last_stream = id;
        if self.closing || self.streams.len() >= self.limits.max_streams as usize {
            frame::rst_stream(&mut self.out, id, frame::REFUSED_STREAM);
            return Ok(());
        }
        let Some(request) = request(decoded.fields) else {
            frame::rst_stream(&mut self.out, id, frame::PROTOCOL_ERROR);
            return Ok(());
        };
        let declared = request.header("content-length").and_then(|n| n.trim().parse::<u64>().ok());
        let stream = Stream {
            request: Some(request),
            buffered: 0,
            recv_window: self.limits.stream_window as i64,
            send_window: self.peer_initial_window,
            remote_closed: end_stream,
            running: false,
            discard: false,
            sending: None,
        };
        self.streams.insert(id, stream);
        if decoded.too_large {
            self.refuse(id, Refusal::HeadersTooLarge, handler);
        } else if let Some(response) = self.streams.get(&id).and_then(|s| s.request.as_ref()).and_then(|r| handler.head(r)) {
            if let Some(s) = self.streams.get_mut(&id) {
                s.discard = true;
                s.request = None;
            }
            self.answer_now(id, response);
        } else if declared.is_some_and(|n| n > self.limits.max_body as u64) {
            self.refuse(id, Refusal::BodyTooLarge, handler);
        } else if end_stream {
            self.dispatch(id);
        }
        Ok(())
    }

    fn data<H: Handler>(&mut self, head: Head, payload: &[u8], handler: &H) -> Result<(), Fatal> {
        if head.stream == 0 {
            return Err(Fatal(frame::PROTOCOL_ERROR, "DATA on stream 0"));
        }
        let len = head.len as i64;
        if len > self.conn_recv_window {
            return Err(Fatal(frame::FLOW_CONTROL_ERROR, "DATA past the connection's window"));
        }
        self.conn_recv_window -= len;
        let Some((from, to)) = frame::unpad(&head, payload) else {
            return Err(Fatal(frame::PROTOCOL_ERROR, "bad padding"));
        };
        let end = head.has(frame::END_STREAM);
        let max_body = self.limits.max_body;
        let stream_window = self.limits.stream_window as i64;
        let mut fault = 0;
        let mut too_large = false;
        let mut finished = false;
        match self.streams.get_mut(&head.stream) {
            None => {
                if head.stream > self.last_stream {
                    return Err(Fatal(frame::PROTOCOL_ERROR, "DATA on an idle stream"));
                }
                // A stream that is closed or was reset: its data is dropped.
            }
            Some(s) => {
                if s.remote_closed {
                    fault = frame::STREAM_CLOSED;
                } else if len > s.recv_window {
                    fault = frame::FLOW_CONTROL_ERROR;
                } else {
                    s.recv_window -= len;
                    if end {
                        s.remote_closed = true;
                    }
                    let mut taken = 0;
                    if !s.discard {
                        if let Some(r) = &mut s.request {
                            if r.body.len() + (to - from) > max_body {
                                too_large = true;
                            } else {
                                r.body.extend_from_slice(&payload[from..to]);
                                taken = to - from;
                            }
                        }
                    }
                    s.buffered += taken;
                    self.buffered += taken;
                    if !end && !s.discard && !too_large && s.recv_window < stream_window / 2 {
                        frame::window_update(&mut self.out, head.stream, (stream_window - s.recv_window) as u32);
                        s.recv_window = stream_window;
                    }
                    finished = end && !s.discard && !too_large;
                }
            }
        }
        if fault != 0 {
            self.reset(head.stream, fault);
        } else if too_large {
            self.refuse(head.stream, Refusal::BodyTooLarge, handler);
        } else if finished {
            self.dispatch(head.stream);
        }
        self.top_up();
        Ok(())
    }

    /// Opens the connection's window as far as its buffer allows. If the buffer is full and no
    /// handler will free it, the stream holding the most is refused, so the rest can go on.
    fn top_up(&mut self) {
        let room = self.limits.connection_buffer.saturating_sub(self.buffered);
        if room == 0 && self.running == 0 {
            let mut largest: Option<(u32, usize)> = None;
            for (id, s) in &self.streams {
                if !s.running && !s.discard && s.buffered > largest.map_or(0, |l| l.1) {
                    largest = Some((*id, s.buffered));
                }
            }
            if let Some((id, _)) = largest {
                if let Some(s) = self.streams.get_mut(&id) {
                    s.discard = true;
                    self.buffered -= s.buffered;
                    s.buffered = 0;
                    s.request = None;
                }
                self.answer_now(id, Response::new(503));
            }
        }
        let room = self.limits.connection_buffer.saturating_sub(self.buffered);
        let target = (room.min(CONNECTION_WINDOW as usize)) as i64;
        if target > self.conn_recv_window && self.conn_recv_window <= target / 2 {
            frame::window_update(&mut self.out, 0, (target - self.conn_recv_window) as u32);
            self.conn_recv_window = target;
        }
    }

    /// Hands a whole request to the handler.
    fn dispatch(&mut self, id: u32) {
        if let Some(s) = self.streams.get_mut(&id) {
            if let Some(request) = s.request.take() {
                s.running = true;
                self.running += 1;
                self.ready.push((id, request));
            }
        }
    }

    /// Answers a request before it was whole, then drops the rest of it.
    fn refuse<H: Handler>(&mut self, id: u32, why: Refusal, handler: &H) {
        let Some(s) = self.streams.get_mut(&id) else {
            return;
        };
        let request = s.request.take().unwrap_or_default();
        s.discard = true;
        self.buffered -= s.buffered;
        s.buffered = 0;
        let response = handler.refuse(&request, why);
        self.answer_now(id, response);
    }

    /// The handler's answer for stream `id`.
    fn answer(&mut self, id: u32, response: Response) {
        let Some(s) = self.streams.get_mut(&id) else {
            return;
        };
        s.running = false;
        self.buffered -= s.buffered;
        s.buffered = 0;
        if s.discard {
            self.streams.remove(&id);
            self.top_up();
            return;
        }
        self.top_up();
        self.answer_now(id, response);
    }

    fn answer_now(&mut self, id: u32, response: Response) {
        let Response { status, headers, body, trailers } = response;
        let mut fields = vec![(":status".to_string(), status.to_string())];
        fields.extend(headers);
        let mut block = Vec::new();
        hpack::encode(&fields, &mut block);
        let only = body.is_empty() && trailers.is_empty();
        frame::headers(&mut self.out, id, &block, only, self.peer_max_frame);
        if only {
            self.finish(id);
            return;
        }
        if let Some(s) = self.streams.get_mut(&id) {
            s.sending = Some(Sending { data: body, at: 0, trailers });
        }
        self.send(id);
    }

    /// Sends what flow control allows of stream `id`'s response.
    fn send(&mut self, id: u32) {
        let Some(s) = self.streams.get_mut(&id) else {
            return;
        };
        let Some(sending) = &mut s.sending else {
            return;
        };
        while sending.at < sending.data.len() && self.conn_send_window > 0 && s.send_window > 0 {
            let left = sending.data.len() - sending.at;
            let n = left.min(self.peer_max_frame).min(self.conn_send_window as usize).min(s.send_window as usize);
            let last = n == left && sending.trailers.is_empty();
            frame::write(&mut self.out, frame::DATA, if last { frame::END_STREAM } else { 0 }, id, &sending.data[sending.at..sending.at + n]);
            sending.at += n;
            self.conn_send_window -= n as i64;
            s.send_window -= n as i64;
        }
        if sending.at < sending.data.len() {
            return;
        }
        if !sending.trailers.is_empty() {
            let mut block = Vec::new();
            hpack::encode(&sending.trailers, &mut block);
            frame::headers(&mut self.out, id, &block, true, self.peer_max_frame);
        }
        s.sending = None;
        self.finish(id);
    }

    fn send_all(&mut self) {
        let waiting: Vec<u32> = self.streams.iter().filter(|(_, s)| s.sending.is_some()).map(|(id, _)| *id).collect();
        for id in waiting {
            self.send(id);
        }
    }

    /// Our side of stream `id` has ended. If the peer's hasn't, it is told to stop.
    fn finish(&mut self, id: u32) {
        if let Some(s) = self.streams.remove(&id) {
            self.buffered -= s.buffered;
            if !s.remote_closed {
                frame::rst_stream(&mut self.out, id, frame::NO_ERROR);
            }
        }
    }

    /// A stream error: the stream is reset with `code`.
    fn reset(&mut self, id: u32, code: u32) {
        frame::rst_stream(&mut self.out, id, code);
        self.drop_stream(id);
    }

    /// The stream is gone. If its handler runs, the entry stays, to count against the limit,
    /// until the answer comes and is dropped.
    fn drop_stream(&mut self, id: u32) {
        let running = match self.streams.get_mut(&id) {
            Some(s) => {
                s.discard = true;
                s.sending = None;
                s.running
            }
            None => return,
        };
        if !running {
            if let Some(s) = self.streams.remove(&id) {
                self.buffered -= s.buffered;
            }
        }
    }
}

/// A request from its header fields, or `None` if they are malformed (RFC 9113 8.2 and 8.3).
fn request(fields: Vec<(String, String)>) -> Option<Request> {
    let mut r = Request::default();
    let mut regular = false;
    let mut seen = [false; 4];
    for (name, value) in fields {
        if name.bytes().any(|b| b.is_ascii_uppercase()) || name.is_empty() {
            return None;
        }
        if let Some(pseudo) = name.strip_prefix(':') {
            let i = match pseudo {
                "method" => 0,
                "scheme" => 1,
                "authority" => 2,
                "path" => 3,
                _ => return None,
            };
            if regular || seen[i] {
                return None;
            }
            seen[i] = true;
            match i {
                0 => r.method = value,
                1 => r.scheme = value,
                2 => r.authority = value,
                _ => r.path = value,
            }
            continue;
        }
        regular = true;
        match name.as_str() {
            "connection" | "keep-alive" | "proxy-connection" | "transfer-encoding" | "upgrade" => return None,
            "te" if value != "trailers" => return None,
            _ => {}
        }
        r.headers.push((name, value));
    }
    if r.method.is_empty() || (r.method != "CONNECT" && (r.path.is_empty() || r.scheme.is_empty())) {
        return None;
    }
    Some(r)
}
