use crate::encode::Message;
use crate::schema::field_number;

pub fn encode_response(partial_success: Option<(u64, &str)>) -> Vec<u8> {
    let Some((rejected, error_message)) = partial_success else {
        return Vec::new();
    };
    let mut partial = Message::new();
    partial.varint(field_number::REJECTED_COUNT, rejected).string(field_number::ERROR_MESSAGE, error_message);
    let mut response = Message::new();
    response.message(field_number::PARTIAL_SUCCESS, &partial);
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
