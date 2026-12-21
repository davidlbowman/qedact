//! The protobuf answer to an export request.

use crate::encode::Message;
use crate::schema::Signal;

/// The `Export*ServiceResponse` of `signal`, as protobuf: empty, or with a partial success of
/// `(rejected, error_message)`. The rejected count is `rejected_spans`, `rejected_log_records` or
/// `rejected_data_points`, by signal; all three are field 1.
pub fn response(signal: Signal, partial_success: Option<(u64, &str)>) -> Vec<u8> {
    let _ = signal;
    let Some((rejected, error)) = partial_success else {
        return Vec::new();
    };
    let mut partial = Message::new();
    partial.varint(1, rejected).string(2, error);
    let mut out = Message::new();
    out.message(1, &partial);
    out.into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_partial_success() {
        assert_eq!(response(Signal::Traces, None), Vec::<u8>::new());
        assert_eq!(response(Signal::Logs, Some((3, "no"))), vec![0x0a, 6, 0x08, 3, 0x12, 2, b'n', b'o']);
    }
}
