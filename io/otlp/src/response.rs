use crate::encode::Message;
use crate::field::partial_success;

pub fn encode_response(partial_success: Option<(u64, &str)>) -> Vec<u8> {
    let Some((rejected, error_message)) = partial_success else {
        return Vec::new();
    };
    let mut partial = Message::new();
    partial.varint(partial_success::REJECTED_COUNT, rejected).string(partial_success::ERROR_MESSAGE, error_message);
    let mut response = Message::new();
    response.message(partial_success::IN_RESPONSE, &partial);
    response.into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_nothing_on_full_success_and_the_partial_success_otherwise() {
        assert_eq!(encode_response(None), Vec::<u8>::new());
        assert_eq!(encode_response(Some((3, "no"))), vec![0x0a, 6, 0x08, 3, 0x12, 2, b'n', b'o']);
    }
}
