use std::collections::BTreeMap;
use std::io::{self, ErrorKind, Read, Write};
use std::sync::mpsc::{sync_channel, Receiver, RecvTimeoutError, SyncSender};
use std::time::{Duration, Instant};

use crate::frame::{self, FrameHeader};
use crate::hpack::{self, Decoder};
use crate::{Handler, Limits, Refusal, Request, Response, Transport};

const CLIENT_HEADER_TABLE_SIZE: usize = 4096;
const MAX_CONNECTION_RECEIVE_WINDOW: i64 = 16 << 20;
const READ_SIZE: usize = 64 * 1024;
const EVENT_QUEUE_LENGTH: usize = 64;
const HEADER_BLOCK_SLACK: usize = 16 * 1024;
const SHORTEST_EVENT_WAIT: Duration = Duration::from_millis(10);

struct ConnectionError {
    code: u32,
    reason: &'static str,
}

fn connection_error(code: u32, reason: &'static str) -> Result<(), ConnectionError> {
    Err(ConnectionError { code, reason })
}

enum Event {
    Read(Vec<u8>),
    PeerClosed,
    Answer(u32, Response),
}

struct OutgoingBody {
    data: Vec<u8>,
    sent: usize,
    trailers: Vec<(String, String)>,
}

struct Stream {
    request: Option<Request>,
    buffered: usize,
    receive_window: i64,
    send_window: i64,
    peer_ended: bool,
    handler_running: bool,
    discarded: bool,
    outgoing: Option<OutgoingBody>,
}

pub fn serve_connection<T: Transport, H: Handler>(transport: T, limits: Limits, idle: Duration, handler: &H) -> io::Result<()> {
    let (reader, mut writer) = transport.split()?;
    let (events, receiver) = sync_channel::<Event>(EVENT_QUEUE_LENGTH);
    let mut connection = Connection::new(limits);
    std::thread::scope(|scope| {
        let reader_events = events.clone();
        scope.spawn(move || forward_reads(reader, reader_events));
        let mut result = connection.start(&mut writer);
        if result.is_err() {
            connection.reading_over = true;
        }
        let mut reader_finished = false;
        while result.is_ok() && !connection.is_finished() {
            for (stream_id, request) in connection.ready.drain(..) {
                let answers = events.clone();
                scope.spawn(move || {
                    let response = handler.handle(request);
                    let _ = answers.send(Event::Answer(stream_id, response));
                });
            }
            let mut next = match receiver.recv_timeout(connection.time_until_idle_check(idle)) {
                Ok(event) => Some(event),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => break,
            };
            loop {
                match next {
                    Some(Event::Read(bytes)) => connection.receive(&bytes, handler),
                    Some(Event::PeerClosed) => {
                        reader_finished = true;
                        connection.reading_over = true;
                    }
                    Some(Event::Answer(stream_id, response)) => {
                        connection.handlers_running -= 1;
                        if !connection.reading_over {
                            connection.answer(stream_id, response);
                        }
                    }
                    None => connection.close_if_idle(idle),
                }
                next = match receiver.try_recv() {
                    Ok(event) => Some(event),
                    Err(_) => break,
                };
            }
            result = connection.flush(&mut writer);
        }
        let _ = connection.flush(&mut writer);
        T::close(&mut writer);
        drain_until_reader_and_handlers_finish(&receiver, reader_finished, &mut connection.handlers_running);
        result
    })
}

fn drain_until_reader_and_handlers_finish(receiver: &Receiver<Event>, mut reader_finished: bool, handlers_running: &mut usize) {
    while !reader_finished || *handlers_running > 0 {
        match receiver.recv() {
            Ok(Event::PeerClosed) => reader_finished = true,
            Ok(Event::Answer(_, _)) => *handlers_running -= 1,
            Ok(Event::Read(_)) => {}
            Err(_) => break,
        }
    }
}

fn forward_reads<R: Read>(mut reader: R, events: SyncSender<Event>) {
    loop {
        let mut buffer = vec![0u8; READ_SIZE];
        match reader.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => {
                buffer.truncate(read);
                if events.send(Event::Read(buffer)).is_err() {
                    return;
                }
            }
            Err(error) if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted) => {}
            Err(_) => break,
        }
    }
    let _ = events.send(Event::PeerClosed);
}

struct Connection {
    limits: Limits,
    input: Vec<u8>,
    consumed: usize,
    output: Vec<u8>,
    decoder: Decoder,
    streams: BTreeMap<u32, Stream>,
    ready: Vec<(u32, Request)>,
    handlers_running: usize,
    last_stream: u32,
    header_block_in_progress: Option<(u32, Vec<u8>, bool)>,
    preface_received: bool,
    going_away: bool,
    reading_over: bool,
    connection_receive_window: i64,
    connection_send_window: i64,
    peer_initial_window: i64,
    peer_max_frame: usize,
    buffered: usize,
    last_heard: Instant,
}

impl Connection {
    fn new(limits: Limits) -> Connection {
        let mut limits = limits;
        limits.max_frame = limits.max_frame.clamp(frame::DEFAULT_MAX_FRAME_SIZE, frame::LARGEST_MAX_FRAME_SIZE);
        limits.stream_window = limits.stream_window.clamp(frame::DEFAULT_WINDOW_SIZE as u32, frame::MAX_WINDOW_SIZE as u32);
        limits.connection_buffer = limits.connection_buffer.max(limits.max_body.saturating_add(limits.stream_window as usize));
        limits.max_streams = limits.max_streams.max(1);
        Connection {
            limits,
            input: Vec::new(),
            consumed: 0,
            output: Vec::new(),
            decoder: Decoder::new(CLIENT_HEADER_TABLE_SIZE),
            streams: BTreeMap::new(),
            ready: Vec::new(),
            handlers_running: 0,
            last_stream: 0,
            header_block_in_progress: None,
            preface_received: false,
            going_away: false,
            reading_over: false,
            connection_receive_window: frame::DEFAULT_WINDOW_SIZE,
            connection_send_window: frame::DEFAULT_WINDOW_SIZE,
            peer_initial_window: frame::DEFAULT_WINDOW_SIZE,
            peer_max_frame: frame::DEFAULT_MAX_FRAME_SIZE,
            buffered: 0,
            last_heard: Instant::now(),
        }
    }

    fn start<W: Write>(&mut self, writer: &mut W) -> io::Result<()> {
        let mut settings = vec![
            (frame::ENABLE_PUSH, 0),
            (frame::MAX_CONCURRENT_STREAMS, self.limits.max_streams),
            (frame::INITIAL_WINDOW_SIZE, self.limits.stream_window),
            (frame::MAX_HEADER_LIST_SIZE, self.limits.max_header_list.min(u32::MAX as usize) as u32),
        ];
        if self.limits.max_frame != frame::DEFAULT_MAX_FRAME_SIZE {
            settings.push((frame::MAX_FRAME_SIZE, self.limits.max_frame as u32));
        }
        frame::write_settings(&mut self.output, &settings);
        self.replenish_connection_window();
        self.flush(writer)
    }

    fn flush<W: Write>(&mut self, writer: &mut W) -> io::Result<()> {
        if self.output.is_empty() {
            return Ok(());
        }
        let result = writer.write_all(&self.output).and_then(|_| writer.flush());
        self.output.clear();
        result
    }

    fn is_finished(&self) -> bool {
        let no_more_streams = self.reading_over || self.going_away && self.streams.is_empty();
        no_more_streams && self.handlers_running == 0 && self.ready.is_empty()
    }

    fn time_until_idle_check(&self, idle: Duration) -> Duration {
        idle.saturating_sub(self.last_heard.elapsed()).max(SHORTEST_EVENT_WAIT)
    }

    fn go_away(&mut self, code: u32, reason: &str) {
        frame::write_goaway(&mut self.output, self.last_stream, code, reason);
        self.reading_over = true;
        self.going_away = true;
    }

    fn close_if_idle(&mut self, idle: Duration) {
        let busy = self.handlers_running > 0 || self.streams.values().any(|stream| stream.handler_running || stream.outgoing.is_some());
        if !busy && !self.reading_over && self.last_heard.elapsed() >= idle {
            self.go_away(frame::NO_ERROR, "idle");
        }
    }

    fn receive<H: Handler>(&mut self, bytes: &[u8], handler: &H) {
        if self.reading_over {
            return;
        }
        self.last_heard = Instant::now();
        if self.consumed > 0 && self.consumed == self.input.len() {
            self.input.clear();
            self.consumed = 0;
        } else if self.consumed > READ_SIZE {
            self.input.drain(..self.consumed);
            self.consumed = 0;
        }
        self.input.extend_from_slice(bytes);
        if let Err(ConnectionError { code, reason }) = self.handle_whole_frames(handler) {
            self.go_away(code, reason);
        }
    }

    fn unconsumed(&self) -> &[u8] {
        &self.input[self.consumed..]
    }

    fn check_preface(&mut self) -> Result<bool, ConnectionError> {
        let unconsumed = self.unconsumed();
        let compared = unconsumed.len().min(frame::CLIENT_PREFACE.len());
        if unconsumed[..compared] != frame::CLIENT_PREFACE[..compared] {
            connection_error(frame::PROTOCOL_ERROR, "not the HTTP/2 preface")?;
        }
        if unconsumed.len() < frame::CLIENT_PREFACE.len() + frame::HEADER_LENGTH {
            return Ok(false);
        }
        let first = FrameHeader::parse(&unconsumed[frame::CLIENT_PREFACE.len()..]);
        if first.kind != frame::SETTINGS || first.has_flag(frame::ACK) {
            connection_error(frame::PROTOCOL_ERROR, "the preface must be followed by SETTINGS")?;
        }
        self.consumed += frame::CLIENT_PREFACE.len();
        self.preface_received = true;
        Ok(true)
    }

    fn handle_whole_frames<H: Handler>(&mut self, handler: &H) -> Result<(), ConnectionError> {
        if !self.preface_received && !self.check_preface()? {
            return Ok(());
        }
        loop {
            let available = self.input.len() - self.consumed;
            if available < frame::HEADER_LENGTH {
                return Ok(());
            }
            let header = FrameHeader::parse(self.unconsumed());
            if header.length > self.limits.max_frame {
                connection_error(frame::FRAME_SIZE_ERROR, "frame larger than SETTINGS_MAX_FRAME_SIZE")?;
            }
            if available < frame::HEADER_LENGTH + header.length {
                return Ok(());
            }
            let payload_start = self.consumed + frame::HEADER_LENGTH;
            let payload = self.input[payload_start..payload_start + header.length].to_vec();
            self.consumed = payload_start + header.length;
            self.handle_frame(header, &payload, handler)?;
            if self.reading_over {
                return Ok(());
            }
        }
    }

    fn handle_frame<H: Handler>(&mut self, header: FrameHeader, payload: &[u8], handler: &H) -> Result<(), ConnectionError> {
        if let Some((stream_id, _, _)) = &self.header_block_in_progress {
            if header.kind != frame::CONTINUATION || header.stream != *stream_id {
                connection_error(frame::PROTOCOL_ERROR, "a header block was interrupted")?;
            }
        }
        match header.kind {
            frame::DATA => self.handle_data(header, payload, handler),
            frame::HEADERS => self.handle_headers(header, payload, handler),
            frame::CONTINUATION => self.handle_continuation(header, payload, handler),
            frame::PRIORITY => self.handle_priority(header),
            frame::RST_STREAM => self.handle_rst_stream(header),
            frame::SETTINGS => self.handle_settings(header, payload),
            frame::PUSH_PROMISE => connection_error(frame::PROTOCOL_ERROR, "a client may not push"),
            frame::PING => self.handle_ping(header, payload),
            frame::GOAWAY => self.handle_goaway(header),
            frame::WINDOW_UPDATE => self.handle_window_update(header, payload),
            _ => Ok(()),
        }
    }

    fn handle_headers<H: Handler>(&mut self, header: FrameHeader, payload: &[u8], handler: &H) -> Result<(), ConnectionError> {
        if header.stream == 0 {
            connection_error(frame::PROTOCOL_ERROR, "HEADERS on stream 0")?;
        }
        let Some((mut block_start, block_end)) = frame::unpadded_range(&header, payload) else {
            return connection_error(frame::PROTOCOL_ERROR, "bad padding");
        };
        if header.has_flag(frame::PRIORITY_FLAG) {
            if block_end < block_start + frame::PRIORITY_LENGTH {
                connection_error(frame::FRAME_SIZE_ERROR, "HEADERS too short for its priority")?;
            }
            block_start += frame::PRIORITY_LENGTH;
        }
        let block = payload[block_start..block_end].to_vec();
        self.header_block_in_progress = Some((header.stream, block, header.has_flag(frame::END_STREAM)));
        self.continue_or_end_header_block(header, handler)
    }

    fn handle_continuation<H: Handler>(&mut self, header: FrameHeader, payload: &[u8], handler: &H) -> Result<(), ConnectionError> {
        let Some((_, block, _)) = &mut self.header_block_in_progress else {
            return connection_error(frame::PROTOCOL_ERROR, "CONTINUATION without HEADERS");
        };
        block.extend_from_slice(payload);
        self.continue_or_end_header_block(header, handler)
    }

    fn continue_or_end_header_block<H: Handler>(&mut self, header: FrameHeader, handler: &H) -> Result<(), ConnectionError> {
        if header.has_flag(frame::END_HEADERS) {
            self.end_header_block(handler)
        } else {
            self.check_header_block_size()
        }
    }

    fn handle_priority(&mut self, header: FrameHeader) -> Result<(), ConnectionError> {
        if header.stream == 0 {
            connection_error(frame::PROTOCOL_ERROR, "PRIORITY on stream 0")?;
        }
        if header.length != frame::PRIORITY_LENGTH {
            self.reset(header.stream, frame::FRAME_SIZE_ERROR);
        }
        Ok(())
    }

    fn handle_rst_stream(&mut self, header: FrameHeader) -> Result<(), ConnectionError> {
        if header.stream == 0 {
            connection_error(frame::PROTOCOL_ERROR, "RST_STREAM on stream 0")?;
        }
        if header.length != frame::RST_STREAM_LENGTH {
            connection_error(frame::FRAME_SIZE_ERROR, "RST_STREAM of the wrong size")?;
        }
        if header.stream > self.last_stream {
            connection_error(frame::PROTOCOL_ERROR, "RST_STREAM on an idle stream")?;
        }
        self.forget_stream(header.stream);
        Ok(())
    }

    fn handle_ping(&mut self, header: FrameHeader, payload: &[u8]) -> Result<(), ConnectionError> {
        if header.stream != 0 {
            connection_error(frame::PROTOCOL_ERROR, "PING on a stream")?;
        }
        if header.length != frame::PING_LENGTH {
            connection_error(frame::FRAME_SIZE_ERROR, "PING of the wrong size")?;
        }
        if !header.has_flag(frame::ACK) {
            frame::write(&mut self.output, frame::PING, frame::ACK, 0, payload);
        }
        Ok(())
    }

    fn handle_goaway(&mut self, header: FrameHeader) -> Result<(), ConnectionError> {
        if header.stream != 0 {
            connection_error(frame::PROTOCOL_ERROR, "GOAWAY on a stream")?;
        }
        if !self.going_away {
            self.going_away = true;
            frame::write_goaway(&mut self.output, self.last_stream, frame::NO_ERROR, "");
        }
        Ok(())
    }

    fn handle_settings(&mut self, header: FrameHeader, payload: &[u8]) -> Result<(), ConnectionError> {
        if header.stream != 0 {
            connection_error(frame::PROTOCOL_ERROR, "SETTINGS on a stream")?;
        }
        if header.has_flag(frame::ACK) {
            if header.length != 0 {
                connection_error(frame::FRAME_SIZE_ERROR, "SETTINGS ACK with a payload")?;
            }
            return Ok(());
        }
        if header.length % frame::SETTING_LENGTH != 0 {
            connection_error(frame::FRAME_SIZE_ERROR, "SETTINGS of the wrong size")?;
        }
        for setting in payload.chunks(frame::SETTING_LENGTH) {
            let identifier = u16::from_be_bytes([setting[0], setting[1]]);
            let value = frame::read_u32(&setting[2..]);
            match identifier {
                frame::ENABLE_PUSH if value > 1 => connection_error(frame::PROTOCOL_ERROR, "bad SETTINGS_ENABLE_PUSH")?,
                frame::INITIAL_WINDOW_SIZE => self.set_peer_initial_window(value)?,
                frame::MAX_FRAME_SIZE => {
                    if (value as usize) < frame::DEFAULT_MAX_FRAME_SIZE || value as usize > frame::LARGEST_MAX_FRAME_SIZE {
                        connection_error(frame::PROTOCOL_ERROR, "bad SETTINGS_MAX_FRAME_SIZE")?;
                    }
                    self.peer_max_frame = value as usize;
                }
                _ => {}
            }
        }
        frame::write(&mut self.output, frame::SETTINGS, frame::ACK, 0, &[]);
        self.send_all_waiting();
        Ok(())
    }

    fn set_peer_initial_window(&mut self, value: u32) -> Result<(), ConnectionError> {
        if value as i64 > frame::MAX_WINDOW_SIZE {
            connection_error(frame::FLOW_CONTROL_ERROR, "SETTINGS_INITIAL_WINDOW_SIZE too large")?;
        }
        let change = value as i64 - self.peer_initial_window;
        self.peer_initial_window = value as i64;
        for stream in self.streams.values_mut() {
            stream.send_window += change;
            if stream.send_window > frame::MAX_WINDOW_SIZE {
                connection_error(frame::FLOW_CONTROL_ERROR, "a stream's window grew too large")?;
            }
        }
        Ok(())
    }

    fn handle_window_update(&mut self, header: FrameHeader, payload: &[u8]) -> Result<(), ConnectionError> {
        if header.length != frame::WINDOW_UPDATE_LENGTH {
            connection_error(frame::FRAME_SIZE_ERROR, "WINDOW_UPDATE of the wrong size")?;
        }
        let increment = (frame::read_u32(payload) & 0x7fff_ffff) as i64;
        if header.stream == 0 {
            if increment == 0 {
                connection_error(frame::PROTOCOL_ERROR, "WINDOW_UPDATE of 0")?;
            }
            self.connection_send_window += increment;
            if self.connection_send_window > frame::MAX_WINDOW_SIZE {
                connection_error(frame::FLOW_CONTROL_ERROR, "the connection's window grew too large")?;
            }
            self.send_all_waiting();
            return Ok(());
        }
        if header.stream > self.last_stream {
            connection_error(frame::PROTOCOL_ERROR, "WINDOW_UPDATE on an idle stream")?;
        }
        let mut stream_error = None;
        if let Some(stream) = self.streams.get_mut(&header.stream) {
            if increment == 0 {
                stream_error = Some(frame::PROTOCOL_ERROR);
            } else {
                stream.send_window += increment;
                if stream.send_window > frame::MAX_WINDOW_SIZE {
                    stream_error = Some(frame::FLOW_CONTROL_ERROR);
                }
            }
        }
        match stream_error {
            Some(code) => self.reset(header.stream, code),
            None => self.send_what_flow_control_allows(header.stream),
        }
        Ok(())
    }

    fn check_header_block_size(&self) -> Result<(), ConnectionError> {
        if let Some((_, block, _)) = &self.header_block_in_progress {
            if block.len() > self.limits.max_header_list + HEADER_BLOCK_SLACK {
                connection_error(frame::ENHANCE_YOUR_CALM, "header block too large")?;
            }
        }
        Ok(())
    }

    fn end_header_block<H: Handler>(&mut self, handler: &H) -> Result<(), ConnectionError> {
        self.check_header_block_size()?;
        let Some((stream_id, block, ends_stream)) = self.header_block_in_progress.take() else {
            return Ok(());
        };
        let decoded = match self.decoder.decode(&block, self.limits.max_header_list) {
            Ok(decoded) => decoded,
            Err(hpack::Error(reason)) => return connection_error(frame::COMPRESSION_ERROR, reason),
        };
        if self.streams.contains_key(&stream_id) {
            self.receive_trailers(stream_id, ends_stream);
            return Ok(());
        }
        let is_client_stream = stream_id % 2 == 1;
        if stream_id <= self.last_stream {
            if !is_client_stream {
                connection_error(frame::PROTOCOL_ERROR, "HEADERS on a server stream")?;
            }
            frame::write_rst_stream(&mut self.output, stream_id, frame::STREAM_CLOSED);
            return Ok(());
        }
        if !is_client_stream {
            connection_error(frame::PROTOCOL_ERROR, "a client stream's id must be odd")?;
        }
        self.last_stream = stream_id;
        if self.going_away || self.streams.len() >= self.limits.max_streams as usize {
            frame::write_rst_stream(&mut self.output, stream_id, frame::REFUSED_STREAM);
            return Ok(());
        }
        let Some(request) = request_from_fields(decoded.fields) else {
            frame::write_rst_stream(&mut self.output, stream_id, frame::PROTOCOL_ERROR);
            return Ok(());
        };
        let declared_length = request.header("content-length").and_then(|length| length.trim().parse::<u64>().ok());
        let early_answer = if decoded.over_list_limit { None } else { handler.answer_from_headers(&request) };
        self.streams.insert(
            stream_id,
            Stream {
                request: Some(request),
                buffered: 0,
                receive_window: self.limits.stream_window as i64,
                send_window: self.peer_initial_window,
                peer_ended: ends_stream,
                handler_running: false,
                discarded: false,
                outgoing: None,
            },
        );
        if decoded.over_list_limit {
            self.refuse(stream_id, Refusal::HeadersTooLarge, handler);
        } else if let Some(response) = early_answer {
            if let Some(stream) = self.streams.get_mut(&stream_id) {
                stream.discarded = true;
                stream.request = None;
            }
            self.send_response(stream_id, response);
        } else if declared_length.is_some_and(|length| length > self.limits.max_body as u64) {
            self.refuse(stream_id, Refusal::BodyTooLarge, handler);
        } else if ends_stream {
            self.dispatch(stream_id);
        }
        Ok(())
    }

    fn receive_trailers(&mut self, stream_id: u32, ends_stream: bool) {
        let Some(stream) = self.streams.get_mut(&stream_id) else {
            return;
        };
        if stream.peer_ended {
            self.reset(stream_id, frame::STREAM_CLOSED);
        } else if !ends_stream {
            self.reset(stream_id, frame::PROTOCOL_ERROR);
        } else {
            stream.peer_ended = true;
            self.dispatch(stream_id);
        }
    }

    fn handle_data<H: Handler>(&mut self, header: FrameHeader, payload: &[u8], handler: &H) -> Result<(), ConnectionError> {
        if header.stream == 0 {
            connection_error(frame::PROTOCOL_ERROR, "DATA on stream 0")?;
        }
        let flow_controlled_length = header.length as i64;
        if flow_controlled_length > self.connection_receive_window {
            connection_error(frame::FLOW_CONTROL_ERROR, "DATA past the connection's window")?;
        }
        self.connection_receive_window -= flow_controlled_length;
        let Some((data_start, data_end)) = frame::unpadded_range(&header, payload) else {
            return connection_error(frame::PROTOCOL_ERROR, "bad padding");
        };
        let data = &payload[data_start..data_end];
        let ends_stream = header.has_flag(frame::END_STREAM);
        let max_body = self.limits.max_body;
        let stream_window = self.limits.stream_window as i64;
        let mut stream_error = None;
        let mut body_too_large = false;
        let mut request_complete = false;
        match self.streams.get_mut(&header.stream) {
            None => {
                if header.stream > self.last_stream {
                    connection_error(frame::PROTOCOL_ERROR, "DATA on an idle stream")?;
                }
            }
            Some(stream) if stream.peer_ended => stream_error = Some(frame::STREAM_CLOSED),
            Some(stream) if flow_controlled_length > stream.receive_window => stream_error = Some(frame::FLOW_CONTROL_ERROR),
            Some(stream) => {
                stream.receive_window -= flow_controlled_length;
                if ends_stream {
                    stream.peer_ended = true;
                }
                let mut kept = 0;
                if !stream.discarded {
                    if let Some(request) = &mut stream.request {
                        if request.body.len() + data.len() > max_body {
                            body_too_large = true;
                        } else {
                            request.body.extend_from_slice(data);
                            kept = data.len();
                        }
                    }
                }
                stream.buffered += kept;
                self.buffered += kept;
                let still_wanted = !stream.discarded && !body_too_large;
                if !ends_stream && still_wanted && stream.receive_window < stream_window / 2 {
                    frame::write_window_update(&mut self.output, header.stream, (stream_window - stream.receive_window) as u32);
                    stream.receive_window = stream_window;
                }
                request_complete = ends_stream && still_wanted;
            }
        }
        if let Some(code) = stream_error {
            self.reset(header.stream, code);
        } else if body_too_large {
            self.refuse(header.stream, Refusal::BodyTooLarge, handler);
        } else if request_complete {
            self.dispatch(header.stream);
        }
        self.replenish_connection_window();
        Ok(())
    }

    fn release_buffer(&mut self, stream_id: u32) {
        if let Some(stream) = self.streams.get_mut(&stream_id) {
            self.buffered -= stream.buffered;
            stream.buffered = 0;
        }
    }

    fn shed_largest_waiting_stream(&mut self) {
        let mut largest: Option<(u32, usize)> = None;
        for (stream_id, stream) in &self.streams {
            if !stream.handler_running && !stream.discarded && stream.buffered > largest.map_or(0, |(_, buffered)| buffered) {
                largest = Some((*stream_id, stream.buffered));
            }
        }
        let Some((stream_id, _)) = largest else {
            return;
        };
        self.release_buffer(stream_id);
        if let Some(stream) = self.streams.get_mut(&stream_id) {
            stream.discarded = true;
            stream.request = None;
        }
        self.send_response(stream_id, Response::new(503));
    }

    fn replenish_connection_window(&mut self) {
        let buffer_room = self.limits.connection_buffer.saturating_sub(self.buffered);
        if buffer_room == 0 && self.handlers_running == 0 {
            self.shed_largest_waiting_stream();
        }
        let buffer_room = self.limits.connection_buffer.saturating_sub(self.buffered);
        let target = buffer_room.min(MAX_CONNECTION_RECEIVE_WINDOW as usize) as i64;
        if target > self.connection_receive_window && self.connection_receive_window <= target / 2 {
            frame::write_window_update(&mut self.output, 0, (target - self.connection_receive_window) as u32);
            self.connection_receive_window = target;
        }
    }

    fn dispatch(&mut self, stream_id: u32) {
        if let Some(stream) = self.streams.get_mut(&stream_id) {
            if let Some(request) = stream.request.take() {
                stream.handler_running = true;
                self.handlers_running += 1;
                self.ready.push((stream_id, request));
            }
        }
    }

    fn refuse<H: Handler>(&mut self, stream_id: u32, refusal: Refusal, handler: &H) {
        self.release_buffer(stream_id);
        let Some(stream) = self.streams.get_mut(&stream_id) else {
            return;
        };
        let partial_request = stream.request.take().unwrap_or_default();
        stream.discarded = true;
        let response = handler.refuse(&partial_request, refusal);
        self.send_response(stream_id, response);
    }

    fn answer(&mut self, stream_id: u32, response: Response) {
        self.release_buffer(stream_id);
        let Some(stream) = self.streams.get_mut(&stream_id) else {
            return;
        };
        stream.handler_running = false;
        let discarded = stream.discarded;
        if discarded {
            self.streams.remove(&stream_id);
        }
        self.replenish_connection_window();
        if !discarded {
            self.send_response(stream_id, response);
        }
    }

    fn send_response(&mut self, stream_id: u32, response: Response) {
        let Response { status, headers, body, trailers } = response;
        let mut fields = vec![(":status".to_string(), status.to_string())];
        fields.extend(headers);
        let mut block = Vec::new();
        hpack::encode(&fields, &mut block);
        let headers_only = body.is_empty() && trailers.is_empty();
        frame::write_header_block(&mut self.output, stream_id, &block, headers_only, self.peer_max_frame);
        if headers_only {
            self.end_our_side(stream_id);
            return;
        }
        if let Some(stream) = self.streams.get_mut(&stream_id) {
            stream.outgoing = Some(OutgoingBody { data: body, sent: 0, trailers });
        }
        self.send_what_flow_control_allows(stream_id);
    }

    fn send_what_flow_control_allows(&mut self, stream_id: u32) {
        let Some(stream) = self.streams.get_mut(&stream_id) else {
            return;
        };
        let Some(outgoing) = &mut stream.outgoing else {
            return;
        };
        while outgoing.sent < outgoing.data.len() && self.connection_send_window > 0 && stream.send_window > 0 {
            let unsent = outgoing.data.len() - outgoing.sent;
            let length = unsent.min(self.peer_max_frame).min(self.connection_send_window as usize).min(stream.send_window as usize);
            let is_last = length == unsent && outgoing.trailers.is_empty();
            frame::write(&mut self.output, frame::DATA, if is_last { frame::END_STREAM } else { 0 }, stream_id, &outgoing.data[outgoing.sent..outgoing.sent + length]);
            outgoing.sent += length;
            self.connection_send_window -= length as i64;
            stream.send_window -= length as i64;
        }
        if outgoing.sent < outgoing.data.len() {
            return;
        }
        if !outgoing.trailers.is_empty() {
            let mut block = Vec::new();
            hpack::encode(&outgoing.trailers, &mut block);
            frame::write_header_block(&mut self.output, stream_id, &block, true, self.peer_max_frame);
        }
        stream.outgoing = None;
        self.end_our_side(stream_id);
    }

    fn send_all_waiting(&mut self) {
        let waiting: Vec<u32> = self.streams.iter().filter(|(_, stream)| stream.outgoing.is_some()).map(|(stream_id, _)| *stream_id).collect();
        for stream_id in waiting {
            self.send_what_flow_control_allows(stream_id);
        }
    }

    fn end_our_side(&mut self, stream_id: u32) {
        if let Some(stream) = self.streams.remove(&stream_id) {
            self.buffered -= stream.buffered;
            if !stream.peer_ended {
                frame::write_rst_stream(&mut self.output, stream_id, frame::NO_ERROR);
            }
        }
    }

    fn reset(&mut self, stream_id: u32, code: u32) {
        frame::write_rst_stream(&mut self.output, stream_id, code);
        self.forget_stream(stream_id);
    }

    fn forget_stream(&mut self, stream_id: u32) {
        let handler_running = match self.streams.get_mut(&stream_id) {
            Some(stream) => {
                stream.discarded = true;
                stream.outgoing = None;
                stream.handler_running
            }
            None => return,
        };
        if !handler_running {
            if let Some(stream) = self.streams.remove(&stream_id) {
                self.buffered -= stream.buffered;
            }
        }
    }
}

fn request_from_fields(fields: Vec<(String, String)>) -> Option<Request> {
    let mut request = Request::default();
    let mut regular_field_seen = false;
    let mut pseudo_headers_seen = [false; 4];
    for (name, value) in fields {
        if name.is_empty() || name.bytes().any(|byte| byte.is_ascii_uppercase()) {
            return None;
        }
        if let Some(pseudo_header) = name.strip_prefix(':') {
            let index = match pseudo_header {
                "method" => 0,
                "scheme" => 1,
                "authority" => 2,
                "path" => 3,
                _ => return None,
            };
            if regular_field_seen || pseudo_headers_seen[index] {
                return None;
            }
            pseudo_headers_seen[index] = true;
            match index {
                0 => request.method = value,
                1 => request.scheme = value,
                2 => request.authority = value,
                _ => request.path = value,
            }
            continue;
        }
        regular_field_seen = true;
        match name.as_str() {
            "connection" | "keep-alive" | "proxy-connection" | "transfer-encoding" | "upgrade" => return None,
            "te" if value != "trailers" => return None,
            _ => {}
        }
        request.headers.push((name, value));
    }
    let is_connect = request.method == "CONNECT";
    if request.method.is_empty() || (!is_connect && (request.path.is_empty() || request.scheme.is_empty())) {
        return None;
    }
    Some(request)
}
