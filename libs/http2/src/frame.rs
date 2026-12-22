pub const DATA: u8 = 0;
pub const HEADERS: u8 = 1;
pub const PRIORITY: u8 = 2;
pub const RST_STREAM: u8 = 3;
pub const SETTINGS: u8 = 4;
pub const PUSH_PROMISE: u8 = 5;
pub const PING: u8 = 6;
pub const GOAWAY: u8 = 7;
pub const WINDOW_UPDATE: u8 = 8;
pub const CONTINUATION: u8 = 9;

pub const END_STREAM: u8 = 0x1;
pub const ACK: u8 = 0x1;
pub const END_HEADERS: u8 = 0x4;
pub const PADDED: u8 = 0x8;
pub const PRIORITY_FLAG: u8 = 0x20;

pub const NO_ERROR: u32 = 0;
pub const PROTOCOL_ERROR: u32 = 1;
pub const FLOW_CONTROL_ERROR: u32 = 3;
pub const STREAM_CLOSED: u32 = 5;
pub const FRAME_SIZE_ERROR: u32 = 6;
pub const REFUSED_STREAM: u32 = 7;
pub const COMPRESSION_ERROR: u32 = 9;
pub const ENHANCE_YOUR_CALM: u32 = 11;

pub const ENABLE_PUSH: u16 = 2;
pub const MAX_CONCURRENT_STREAMS: u16 = 3;
pub const INITIAL_WINDOW_SIZE: u16 = 4;
pub const MAX_FRAME_SIZE: u16 = 5;
pub const MAX_HEADER_LIST_SIZE: u16 = 6;

pub const CLIENT_PREFACE: &[u8] = b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n";

pub const HEADER_LENGTH: usize = 9;
pub const SETTING_LENGTH: usize = 6;
pub const PRIORITY_LENGTH: usize = 5;
pub const PING_LENGTH: usize = 8;
pub const RST_STREAM_LENGTH: usize = 4;
pub const WINDOW_UPDATE_LENGTH: usize = 4;
pub const MAX_WINDOW_SIZE: i64 = (1 << 31) - 1;
pub const DEFAULT_WINDOW_SIZE: i64 = 65535;
pub const DEFAULT_MAX_FRAME_SIZE: usize = 16384;
pub const LARGEST_MAX_FRAME_SIZE: usize = (1 << 24) - 1;
const RESERVED_BIT_CLEARED: u32 = 0x7fff_ffff;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameHeader {
    pub length: usize,
    pub kind: u8,
    pub flags: u8,
    pub stream: u32,
}

impl FrameHeader {
    pub fn parse(bytes: &[u8]) -> FrameHeader {
        FrameHeader {
            length: ((bytes[0] as usize) << 16) | ((bytes[1] as usize) << 8) | bytes[2] as usize,
            kind: bytes[3],
            flags: bytes[4],
            stream: u32::from_be_bytes([bytes[5], bytes[6], bytes[7], bytes[8]]) & RESERVED_BIT_CLEARED,
        }
    }

    pub fn has_flag(&self, flag: u8) -> bool {
        self.flags & flag != 0
    }
}

pub fn read_u32(bytes: &[u8]) -> u32 {
    u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
}

pub fn write(output: &mut Vec<u8>, kind: u8, flags: u8, stream: u32, payload: &[u8]) {
    let length = payload.len();
    output.push((length >> 16) as u8);
    output.push((length >> 8) as u8);
    output.push(length as u8);
    output.push(kind);
    output.push(flags);
    output.extend_from_slice(&(stream & RESERVED_BIT_CLEARED).to_be_bytes());
    output.extend_from_slice(payload);
}

pub fn write_settings(output: &mut Vec<u8>, settings: &[(u16, u32)]) {
    let mut payload = Vec::new();
    for (identifier, value) in settings {
        payload.extend_from_slice(&identifier.to_be_bytes());
        payload.extend_from_slice(&value.to_be_bytes());
    }
    write(output, SETTINGS, 0, 0, &payload);
}

pub fn write_window_update(output: &mut Vec<u8>, stream: u32, increment: u32) {
    write(output, WINDOW_UPDATE, 0, stream, &(increment & RESERVED_BIT_CLEARED).to_be_bytes());
}

pub fn write_rst_stream(output: &mut Vec<u8>, stream: u32, error_code: u32) {
    write(output, RST_STREAM, 0, stream, &error_code.to_be_bytes());
}

pub fn write_goaway(output: &mut Vec<u8>, last_stream: u32, error_code: u32, debug_data: &str) {
    let mut payload = Vec::new();
    payload.extend_from_slice(&(last_stream & RESERVED_BIT_CLEARED).to_be_bytes());
    payload.extend_from_slice(&error_code.to_be_bytes());
    payload.extend_from_slice(debug_data.as_bytes());
    write(output, GOAWAY, 0, 0, &payload);
}

pub fn write_header_block(output: &mut Vec<u8>, stream: u32, block: &[u8], end_stream: bool, max_frame: usize) {
    let max_frame = max_frame.max(1);
    let mut at = 0;
    let mut is_first = true;
    loop {
        let fragment_length = (block.len() - at).min(max_frame);
        let is_last = at + fragment_length == block.len();
        let mut flags = if is_last { END_HEADERS } else { 0 };
        if is_first && end_stream {
            flags |= END_STREAM;
        }
        write(output, if is_first { HEADERS } else { CONTINUATION }, flags, stream, &block[at..at + fragment_length]);
        at += fragment_length;
        is_first = false;
        if is_last {
            return;
        }
    }
}

pub fn unpadded_range(header: &FrameHeader, payload: &[u8]) -> Option<(usize, usize)> {
    if !header.has_flag(PADDED) {
        return Some((0, payload.len()));
    }
    let padding = *payload.first()? as usize;
    if padding + 1 > payload.len() {
        return None;
    }
    Some((1, payload.len() - padding))
}
