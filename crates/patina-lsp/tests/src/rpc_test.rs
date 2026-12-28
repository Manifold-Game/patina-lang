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

/// A header may claim any length: what is there is read, and the claim makes no room.
#[test]
fn a_header_claiming_too_much_is_an_error() {
    let raw = format!("Content-Length: {}\r\n\r\n{{}}", usize::MAX);
    let mut r = io::BufReader::new(raw.as_bytes());
    let e = read_frame(&mut r).unwrap_err();
    assert_eq!(e.kind(), io::ErrorKind::UnexpectedEof);
}
