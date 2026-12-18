//! Unit tests of the bounded output buffer and the limits of a read and a write.

use std::sync::Arc;
use std::time::{Duration, Instant};

use super::*;

const TIMEOUT: Duration = Duration::from_secs(10);

/// Wait until the buffer holds at least `least` bytes.
fn filled(output: &Output, least: usize) {
    let started = Instant::now();
    while output.held() < least {
        assert!(started.elapsed() < TIMEOUT, "the reader did not fill it");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_reader_fills_a_bounded_buffer_and_a_close_frees_it() {
    let output = Arc::new(Output::new());
    let reader = {
        let output = Arc::clone(&output);
        std::thread::spawn(move || {
            let chunk = vec![7; READ_CHUNK];
            while output.push_blocking(&chunk) {}
        })
    };
    filled(&output, OUTPUT_BUFFER);
    assert!(output.held() < OUTPUT_BUFFER + READ_CHUNK);

    // reading makes room, and the reader fills it again
    let Read::Bytes(bytes) = output.read(100_000) else {
        panic!("there are bytes to take");
    };
    assert_eq!(bytes.len(), 100_000);
    filled(&output, OUTPUT_BUFFER);
    assert!(output.held() < OUTPUT_BUFFER + READ_CHUNK);

    // a close frees a reader that waits for room, and every read after it is the end
    output.close();
    reader.join().expect("the close freed the reader");
    assert_eq!(output.read(10), Read::End);
    assert!(
        !output.push_blocking(b"late"),
        "a closed buffer takes nothing"
    );
    assert_eq!(output.held(), 0);
}

#[test]
fn a_read_failure_is_said_once_after_the_bytes_and_then_it_is_the_end() {
    let output = Output::new();
    assert!(output.push_blocking(b"abc"));
    output.finish(Err("the stream broke".to_owned()));
    assert_eq!(output.read(2), Read::Bytes(b"ab".to_vec()));
    assert_eq!(output.read(2), Read::Bytes(b"c".to_vec()));
    assert_eq!(output.read(2), Read::Failed("the stream broke".to_owned()));
    assert_eq!(output.read(2), Read::End);
}

/// A read waits for output and takes no more than it was told; the end is said every time it is asked for.
#[test]
fn a_read_waits_for_the_output_and_takes_what_it_was_told() {
    let output = Arc::new(Output::new());
    let reading = {
        let output = Arc::clone(&output);
        std::thread::spawn(move || output.read(2))
    };
    std::thread::sleep(Duration::from_millis(50));
    assert!(!reading.is_finished(), "nothing was written yet");
    assert!(output.push_blocking(b"abc"));
    assert_eq!(reading.join().unwrap(), Read::Bytes(b"ab".to_vec()));
    assert_eq!(output.read(2), Read::Bytes(b"c".to_vec()));
    output.finish(Ok(()));
    assert_eq!(output.read(2), Read::End);
    assert_eq!(output.read(2), Read::End);
}

/// A close ends a read that waits.
#[test]
fn a_close_ends_a_read_that_waits() {
    let output = Arc::new(Output::new());
    let reading = {
        let output = Arc::clone(&output);
        std::thread::spawn(move || output.read(10))
    };
    std::thread::sleep(Duration::from_millis(50));
    output.close();
    assert_eq!(reading.join().unwrap(), Read::End);
}

#[test]
fn a_read_takes_a_whole_number_of_bytes_up_to_the_limit() {
    assert_eq!(read_size(None), Ok(MAX_READ));
    assert_eq!(read_size(Some(1)), Ok(1));
    assert_eq!(read_size(Some(65_536)), Ok(MAX_READ));
    for bad in [0, 65_537, u32::MAX] {
        assert!(read_size(Some(bad)).is_err(), "{bad} was accepted");
    }
    assert_eq!(
        write_data(vec![0; MAX_WRITE]).map(|data| data.len()),
        Ok(MAX_WRITE)
    );
    assert!(write_data(vec![0; MAX_WRITE + 1]).is_err());
}

#[test]
fn history_polls_from_an_offset_and_reports_what_was_dropped() {
    let h = History::new();
    h.push(b"hello ");
    h.push(b"world");
    let c = h.poll(0, 5, false);
    assert_eq!(
        (c.data.as_slice(), c.next, c.truncated),
        (&b"hello"[..], 5, false)
    );
    let c = h.poll(c.next, 100, false);
    assert_eq!((c.data.as_slice(), c.next), (&b" world"[..], 11));
    assert_eq!(h.poll(11, 10, false).data, b"");
    // overflow drops the oldest bytes and says so
    h.push(&vec![b'x'; HISTORY]);
    let c = h.poll(0, 4, false);
    assert!(c.truncated);
    assert_eq!(c.next, 11 + 4);
}

#[test]
fn history_holds_back_a_cut_character() {
    let h = History::new();
    h.push(&"é".as_bytes()[..1]);
    assert_eq!(h.poll(0, 10, false).data, b"");
    assert_eq!(h.poll(0, 10, true).data, &"é".as_bytes()[..1]);
    h.push(&"é".as_bytes()[1..]);
    assert_eq!(h.poll(0, 10, false).data, "é".as_bytes());
}

#[test]
fn a_cut_character_is_held_back_after_an_invalid_byte() {
    let h = History::new();
    let mut bytes = vec![0xFF, b'a'];
    bytes.extend_from_slice(&"é".as_bytes()[..1]);
    h.push(&bytes);
    assert_eq!(h.poll(0, 10, false).data, vec![0xFF, b'a']);
}

#[test]
fn a_small_max_still_advances_over_a_long_character() {
    let h = History::new();
    h.push("é€".as_bytes());
    let mut at = 0;
    let mut seen = Vec::new();
    for _ in 0..10 {
        let c = h.poll(at, 1, true);
        if c.data.is_empty() {
            break;
        }
        assert!(std::str::from_utf8(&c.data).is_ok());
        seen.extend(c.data);
        at = c.next;
    }
    assert_eq!(seen, "é€".as_bytes());
}

#[test]
fn a_character_split_across_pushes_is_not_returned_in_halves() {
    let h = History::new();
    let e = "é".as_bytes();
    h.push(&e[..1]);
    let first = h.poll(0, 1, false);
    assert_eq!((first.data.as_slice(), first.next), (&b""[..], 0));
    h.push(&e[1..]);
    let second = h.poll(0, 1, false);
    assert_eq!((second.data.as_slice(), second.next), (e, 2));
}
