//! Line framing: one JSON-RPC message per `\n`-terminated line, at most [`MAX_MESSAGE_BYTES`].

use tokio_util::codec::LinesCodec;

/// Longest accepted line (excluding the `\n`); a longer one closes the connection.
pub const MAX_MESSAGE_BYTES: usize = 1 << 20;

/// The codec both ends use: lines of at most [`MAX_MESSAGE_BYTES`].
pub fn line_codec() -> LinesCodec {
    LinesCodec::new_with_max_length(MAX_MESSAGE_BYTES)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio_util::bytes::BytesMut;
    use tokio_util::codec::Decoder;

    #[test]
    fn splits_merged_and_partial_lines() {
        let mut codec = line_codec();
        let mut buf = BytesMut::from(&b"{\"a\":1}\n{\"b\":2}\n{\"c\""[..]);
        assert_eq!(
            codec.decode(&mut buf).unwrap().as_deref(),
            Some(r#"{"a":1}"#)
        );
        assert_eq!(
            codec.decode(&mut buf).unwrap().as_deref(),
            Some(r#"{"b":2}"#)
        );
        assert_eq!(codec.decode(&mut buf).unwrap(), None);
        buf.extend_from_slice(b":3}\n");
        assert_eq!(
            codec.decode(&mut buf).unwrap().as_deref(),
            Some(r#"{"c":3}"#)
        );
        assert_eq!(codec.decode(&mut buf).unwrap(), None);
    }

    #[test]
    fn rejects_lines_over_the_limit() {
        let mut codec = line_codec();
        let mut buf = BytesMut::from(&vec![b'x'; MAX_MESSAGE_BYTES + 1][..]);
        assert!(codec.decode(&mut buf).is_err());
    }
}
