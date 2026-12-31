use super::*;

fn buffer_with(entry: Entry, words: usize) -> Vec<u64> {
    let mut buffer = vec![0u64; words];
    // SAFETY: the buffer is larger than one entry and `u64` aligned.
    unsafe { buffer.as_mut_ptr().cast::<Entry>().write(entry) };
    buffer
}

fn empty() -> Entry {
    // SAFETY: every field is an integer.
    unsafe { std::mem::zeroed() }
}

fn refused(buffer: &[u64], used: usize) -> bool {
    matches!(parse(buffer, used), Err(ProcessError::Layout))
}

#[test]
fn a_truncated_header_is_refused() {
    let buffer = buffer_with(empty(), 64);
    assert!(refused(&buffer, 0xFF));
    assert_eq!(parse(&buffer, 0x100).map(|r| r.len()).ok(), Some(1));
}

#[test]
fn an_entry_shorter_than_its_threads_is_refused() {
    let mut entry = empty();
    entry.threads = 2;
    entry.next = 0x100 + 0x50;
    assert!(refused(&buffer_with(entry, 256), 2048));
}

#[test]
fn a_next_offset_beyond_the_data_is_refused() {
    let mut entry = empty();
    entry.next = 0x1000;
    assert!(refused(&buffer_with(entry, 64), 512));
}

#[test]
fn a_name_outside_the_buffer_is_refused() {
    let mut entry = empty();
    entry.name = 0x10;
    entry.name_bytes = 4;
    assert!(refused(&buffer_with(entry, 64), 512));
}

#[test]
fn a_snapshot_without_this_process_fails_validation() {
    assert!(matches!(validate(&[]), Err(ProcessError::Layout)));
}

#[test]
fn the_real_snapshot_validates_and_reuses_its_buffer() {
    let mut snapshot = Snapshot::default();
    let first = snapshot.take().expect("snapshot");
    let capacity = snapshot.buffer.capacity();
    let second = snapshot.take().expect("snapshot");
    assert!(first.iter().all(|r| r.identity.pid != 0));
    assert!(second.iter().any(|r| r.identity.pid == std::process::id()));
    assert!(snapshot.buffer.capacity() >= capacity);
}

#[test]
fn a_name_pointer_that_overflows_is_refused() {
    let mut buffer = buffer_with(empty(), 64);
    let mut entry = empty();
    entry.name_bytes = 4;
    // an even offset from the buffer, just below the end of the address space
    entry.name = (buffer.as_ptr() as usize).wrapping_add(usize::MAX - 1);
    // SAFETY: the buffer is larger than one entry and `u64` aligned.
    unsafe { buffer.as_mut_ptr().cast::<Entry>().write(entry) };
    assert!(refused(&buffer, 512));
}
