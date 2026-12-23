use std::io::{self, BufRead, Read, Write};

use serde_json::Value;

const MAX_HEADER: u64 = 8192;
const MAX_MESSAGE: usize = 16 * 1024 * 1024;

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

pub fn read(input: &mut impl BufRead) -> io::Result<Option<Result<Value, serde_json::Error>>> {
    let mut length = None;
    let mut bytes_left = MAX_HEADER;
    let mut line = String::new();
    loop {
        line.clear();
        let bytes = input.take(bytes_left).read_line(&mut line)? as u64;
        if bytes == 0 && bytes_left == MAX_HEADER {
            return Ok(None);
        }
        bytes_left -= bytes;
        let line = line
            .strip_suffix("\r\n")
            .ok_or_else(|| invalid("invalid LSP header line"))?;
        if line.is_empty() {
            break;
        }
        let (name, value) = line
            .split_once(':')
            .ok_or_else(|| invalid("invalid LSP header"))?;
        if name.eq_ignore_ascii_case("Content-Length") {
            if length.is_some() {
                return Err(invalid("duplicate LSP Content-Length"));
            }
            length = value
                .trim()
                .parse::<usize>()
                .ok()
                .filter(|len| *len <= MAX_MESSAGE);
            if length.is_none() {
                return Err(invalid("invalid LSP Content-Length"));
            }
        }
    }
    let mut message = vec![0; length.ok_or_else(|| invalid("missing LSP Content-Length"))?];
    input.read_exact(&mut message)?;
    Ok(Some(serde_json::from_slice(&message)))
}

pub fn write(output: &mut impl Write, value: &Value) -> io::Result<()> {
    let json = serde_json::to_vec(value)?;
    write!(output, "Content-Length: {}\r\n\r\n", json.len())?;
    output.write_all(&json)?;
    output.flush()
}

#[cfg(test)]
mod tests {
    use std::io::{self, Cursor};

    use serde_json::json;

    use super::{MAX_HEADER, MAX_MESSAGE, read, write};

    #[test]
    fn round_trips_valid_json_message_and_handles_eof() {
        let mut buf = Vec::new();
        let payload = json!({"jsonrpc": "2.0", "id": 1, "method": "shutdown"});
        write(&mut buf, &payload).unwrap();

        let mut cursor = Cursor::new(buf);
        let parsed = read(&mut cursor).unwrap().unwrap().unwrap();
        assert_eq!(parsed, payload);
        assert!(read(&mut cursor).unwrap().is_none());
    }

    #[test]
    fn rejects_header_exceeding_max_header_bytes() {
        let padding = "x".repeat(MAX_HEADER as usize);
        let raw = format!("X-Padding: {padding}\r\nContent-Length: 2\r\n\r\n{{}}");
        let err = read(&mut Cursor::new(raw.into_bytes())).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
        assert_eq!(err.to_string(), "invalid LSP header line");
    }

    #[test]
    fn accepts_header_within_max_header_bytes() {
        let prefix = "Content-Length: 2\r\nX-Pad: ";
        let suffix = "\r\n\r\n";
        let pad_len = (MAX_HEADER as usize) - prefix.len() - suffix.len();
        let raw = format!("{prefix}{}{suffix}{{}}", "a".repeat(pad_len));
        let parsed = read(&mut Cursor::new(raw.into_bytes()))
            .unwrap()
            .unwrap()
            .unwrap();
        assert_eq!(parsed, json!({}));
    }

    #[test]
    fn rejects_content_length_exceeding_16_mib() {
        let too_large = MAX_MESSAGE + 1;
        let raw = format!("Content-Length: {too_large}\r\n\r\n");
        let err = read(&mut Cursor::new(raw.into_bytes())).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
        assert_eq!(err.to_string(), "invalid LSP Content-Length");
    }

    #[test]
    fn rejects_duplicate_content_length_headers() {
        let raw = b"Content-Length: 2\r\ncontent-length: 2\r\n\r\n{}";
        let err = read(&mut Cursor::new(&raw[..])).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
        assert_eq!(err.to_string(), "duplicate LSP Content-Length");
    }

    #[test]
    fn rejects_lf_only_header_newlines() {
        let raw = b"Content-Length: 2\n\n{}";
        let err = read(&mut Cursor::new(&raw[..])).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
        assert_eq!(err.to_string(), "invalid LSP header line");
    }

    #[test]
    fn rejects_missing_content_length_and_malformed_header_field() {
        let missing = b"Content-Type: application/vscode-jsonrpc; charset=utf-8\r\n\r\n{}";
        let err = read(&mut Cursor::new(&missing[..])).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
        assert_eq!(err.to_string(), "missing LSP Content-Length");

        let no_colon = b"Content-Length 2\r\n\r\n{}";
        let err = read(&mut Cursor::new(&no_colon[..])).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
        assert_eq!(err.to_string(), "invalid LSP header");
    }

    #[test]
    fn reports_truncated_body_and_invalid_json_payload() {
        let truncated = b"Content-Length: 10\r\n\r\n{}";
        let err = read(&mut Cursor::new(&truncated[..])).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::UnexpectedEof);

        let bad_json = b"Content-Length: 1\r\n\r\n{";
        let payload = read(&mut Cursor::new(&bad_json[..])).unwrap().unwrap();
        assert!(payload.is_err());
    }
}
