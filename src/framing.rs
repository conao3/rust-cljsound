use std::io::{self, BufRead, Read, Write};

use serde_json::Value;

const MAX_HEADER: u64 = 8192;
const MAX_MESSAGE: usize = 16 * 1024 * 1024;

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

pub fn read(input: &mut impl BufRead) -> io::Result<Option<Value>> {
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
    serde_json::from_slice(&message)
        .map(Some)
        .map_err(io::Error::other)
}

pub fn write(output: &mut impl Write, value: &Value) -> io::Result<()> {
    let json = serde_json::to_vec(value)?;
    write!(output, "Content-Length: {}\r\n\r\n", json.len())?;
    output.write_all(&json)?;
    output.flush()
}
