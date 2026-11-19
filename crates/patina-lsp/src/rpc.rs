//! JSON-RPC 2.0 over a byte stream, as LSP frames it: a `Content-Length` header, a
//! blank line, then that many bytes of JSON (LSP 3.17, "Base Protocol").
//!
//! Messages are `serde_json::Value`s with a thin typed layer: the server builds and
//! reads the few shapes milestone 1 needs by hand (spec C-L1: no protocol crate).

use std::io::{self, BufRead, Write};

use serde_json::{Value, json};

/// A message from the client.
#[derive(Clone, Debug, PartialEq)]
pub enum Message {
    Request {
        id: Value,
        method: String,
        params: Value,
    },
    Notification {
        method: String,
        params: Value,
    },
    /// An answer to a request the server sent.
    Response {
        id: Value,
    },
}

impl Message {
    pub fn from_json(v: Value) -> Result<Message, String> {
        let Value::Object(mut o) = v else {
            return Err("a message is a JSON object".into());
        };
        let params = o.remove("params").unwrap_or(Value::Null);
        match (o.remove("id"), o.remove("method")) {
            (Some(id), Some(Value::String(method))) => Ok(Message::Request { id, method, params }),
            (None, Some(Value::String(method))) => Ok(Message::Notification { method, params }),
            (Some(id), None) => Ok(Message::Response { id }),
            _ => Err("a message has a method, an id, or both".into()),
        }
    }
}

/// The error codes the server answers with (JSON-RPC and LSP).
pub mod code {
    pub const PARSE_ERROR: i64 = -32700;
    pub const INVALID_REQUEST: i64 = -32600;
    pub const METHOD_NOT_FOUND: i64 = -32601;
    pub const INVALID_PARAMS: i64 = -32602;
    pub const INTERNAL_ERROR: i64 = -32603;
    /// A request before `initialize`.
    pub const SERVER_NOT_INITIALIZED: i64 = -32002;
    pub const REQUEST_CANCELLED: i64 = -32800;
}

pub fn response(id: &Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

pub fn error(id: &Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

pub fn notification(method: &str, params: Value) -> Value {
    json!({ "jsonrpc": "2.0", "method": method, "params": params })
}

/// Read one frame. `Ok(None)` at the end of the stream; an unreadable frame is an
/// error the caller reports and the stream is given up (its framing is lost).
pub fn read_frame(r: &mut impl BufRead) -> io::Result<Option<Vec<u8>>> {
    let mut length: Option<usize> = None;
    let mut line = String::new();
    loop {
        line.clear();
        if r.read_line(&mut line)? == 0 {
            return match length {
                None => Ok(None),
                Some(_) => Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "the stream ended inside a header",
                )),
            };
        }
        let l = line.trim_end_matches(['\r', '\n']);
        if l.is_empty() {
            // A blank line before any header is noise between frames.
            if length.is_none() {
                continue;
            }
            break;
        }
        let Some((name, value)) = l.split_once(':') else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("a header line without a colon: {l:?}"),
            ));
        };
        if name.trim().eq_ignore_ascii_case("content-length") {
            length = Some(value.trim().parse().map_err(|_| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("Content-Length is no number: {value:?}"),
                )
            })?);
        }
    }
    let n = length.unwrap_or(0);
    let mut body = vec![0; n];
    r.read_exact(&mut body)?;
    Ok(Some(body))
}

/// Write one message as a frame, and flush it.
pub fn write_frame(w: &mut impl Write, msg: &Value) -> io::Result<()> {
    let body = serde_json::to_vec(msg).map_err(io::Error::other)?;
    write!(w, "Content-Length: {}\r\n\r\n", body.len())?;
    w.write_all(&body)?;
    w.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_round_trip_and_tell_messages_apart() {
        let mut out = Vec::new();
        write_frame(
            &mut out,
            &json!({"jsonrpc": "2.0", "id": 1, "method": "a", "params": {"é": 1}}),
        )
        .unwrap();
        write_frame(&mut out, &notification("b", json!(null))).unwrap();
        write_frame(&mut out, &response(&json!(7), json!(null))).unwrap();
        let mut r = io::BufReader::new(&out[..]);
        let mut got = Vec::new();
        while let Some(f) = read_frame(&mut r).unwrap() {
            got.push(Message::from_json(serde_json::from_slice(&f).unwrap()).unwrap());
        }
        assert_eq!(got.len(), 3);
        assert!(matches!(&got[0], Message::Request { method, .. } if method == "a"));
        assert!(matches!(&got[1], Message::Notification { method, .. } if method == "b"));
        assert!(matches!(&got[2], Message::Response { .. }));
    }

    #[test]
    fn headers_are_read_whatever_their_case_and_extra_headers_skipped() {
        let body = br#"{"jsonrpc":"2.0","method":"x"}"#;
        let mut raw = format!(
            "content-length: {}\r\nContent-Type: application/vscode-jsonrpc; charset=utf-8\r\n\r\n",
            body.len()
        )
        .into_bytes();
        raw.extend_from_slice(body);
        let mut r = io::BufReader::new(&raw[..]);
        assert_eq!(read_frame(&mut r).unwrap().unwrap(), body);
        assert_eq!(read_frame(&mut r).unwrap(), None);
    }

    #[test]
    fn a_stream_cut_inside_a_frame_is_an_error() {
        let mut r = io::BufReader::new(&b"Content-Length: 10\r\n\r\n{}"[..]);
        assert!(read_frame(&mut r).is_err());
    }
}
