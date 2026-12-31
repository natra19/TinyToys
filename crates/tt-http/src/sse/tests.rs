use super::*;

fn all(chunks: &[&[u8]]) -> Vec<Item> {
    let mut parser = Parser::new();
    let mut items = Vec::new();
    for chunk in chunks {
        parser.push(chunk, &mut |item| items.push(item)).unwrap();
    }
    items
}

fn event(event: &str, data: &str, id: &str) -> Item {
    Item::Event(Event {
        event: event.to_owned(),
        data: data.to_owned(),
        id: id.to_owned(),
    })
}

#[test]
fn every_line_ending_and_field_at_every_split() {
    let stream = "\u{feff}: hi\r\nevent: add\rdata: ti\u{1ebf}ng\ndata:  two\r\ndata\r\nid: 7\r\n\
                  nope: x\r\n\r\ndata:x\n\nevent: lost\n\ndata: y\r\rdata: unfinished\n";
    let expected = vec![
        event("add", "ti\u{1ebf}ng\n two\n", "7"),
        event("message", "x", "7"),
        event("message", "y", "7"),
    ];
    let bytes = stream.as_bytes();
    for at in 0..=bytes.len() {
        assert_eq!(
            all(&[&bytes[..at], &bytes[at..]]),
            expected,
            "split at {at}"
        );
    }
    let single: Vec<&[u8]> = bytes.chunks(1).collect();
    assert_eq!(all(&single), expected);
}

#[test]
fn retry_and_id_rules() {
    let mut parser = Parser::new();
    let mut items = Vec::new();
    let stream = b"retry: 250\nretry: -1\nretry: 2s\nid: a\nid: b\0c\ndata: 1\n\n";
    parser.push(stream, &mut |item| items.push(item)).unwrap();
    assert_eq!(parser.retry(), Some(250));
    assert_eq!(items, [event("message", "1", "a")]);
    parser
        .push(b"retry: 99999999999999999999999\n", &mut |_| {})
        .unwrap();
    assert_eq!(parser.retry(), Some(u64::MAX));
}

#[test]
fn garbage_and_an_empty_data_line() {
    assert_eq!(all(&[b"\xff\xfe\n:::\n\n"]), []);
    assert_eq!(all(&[b"data\n\n"]), [event("message", "", "")]);
    assert_eq!(
        all(&[b"data: \xc3\n\n"]),
        [event("message", "\u{fffd}", "")]
    );
}

#[test]
fn oversized_events_are_dropped_and_the_next_one_arrives() {
    let long = vec![b'a'; MAX_EVENT + 100];
    let items = all(&[b"data: ", &long, b"\ndata: more\n\ndata: ok\n\n"]);
    assert_eq!(items, [Item::Oversized, event("message", "ok", "")]);
    // Many lines that add up, and a long comment that costs nothing.
    let line = [b"data: ".as_slice(), &vec![b'b'; MAX_EVENT / 2], b"\n"].concat();
    assert_eq!(all(&[&line, &line, &line, b"\n"]), [Item::Oversized]);
    let comment = [b":".as_slice(), &long, b"\ndata: kept\n\n"].concat();
    assert_eq!(all(&[&comment]), [event("message", "kept", "")]);
}

#[test]
fn long_fields_are_ignored_and_events_are_counted() {
    let id = [
        b"id: ".as_slice(),
        &vec![b'i'; MAX_FIELD + 1],
        b"\ndata: 1\n\n",
    ]
    .concat();
    assert_eq!(all(&[&id]), [event("message", "1", "")]);
    let mut parser = Parser::new();
    parser.events = MAX_EVENTS;
    assert_eq!(parser.push(b"data: x\n\n", &mut |_| {}), Err(TooManyEvents));
}
