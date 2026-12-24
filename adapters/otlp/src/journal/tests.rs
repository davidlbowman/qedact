use super::*;

pub(crate) fn scratch_folder(name: &str) -> String {
    let folder = format!("{}/journal-{name}", std::env::var("TEST_TMPDIR").unwrap_or_else(|_| "/tmp".to_string()));
    let _ = std::fs::remove_dir_all(&folder);
    folder
}

fn export(signal: Signal, body: &[u8]) -> Export {
    Export { signal, gzipped_body: body.to_vec() }
}

#[test]
fn keeps_what_it_wrote_across_a_reopen_in_order() {
    let folder = scratch_folder("reopen");
    let (journal, recovery) = Journal::open(&folder).unwrap();
    assert!(recovery.entries.is_empty());
    let first = journal.write(&export(Signal::Logs, b"first")).unwrap();
    journal.write(&export(Signal::Traces, b"second")).unwrap();
    journal.write(&export(Signal::Metrics, b"third")).unwrap();
    journal.remove(&first);
    drop(journal);
    let (journal, recovery) = Journal::open(&folder).unwrap();
    let sequences: Vec<u64> = recovery.entries.iter().map(|entry| entry.sequence).collect();
    assert_eq!(sequences, vec![1, 2]);
    assert_eq!(journal.read(&recovery.entries[0]).unwrap().gzipped_body, b"second");
    assert_eq!(journal.read(&recovery.entries[1]).unwrap().signal, Signal::Metrics);
    assert_eq!(journal.write(&export(Signal::Logs, b"fourth")).unwrap().sequence, 3);
}

#[test]
fn discards_torn_and_corrupt_records_when_it_recovers() {
    let folder = scratch_folder("damage");
    let (journal, _) = Journal::open(&folder).unwrap();
    let kept = journal.write(&export(Signal::Logs, b"kept")).unwrap();
    let flipped = journal.write(&export(Signal::Logs, b"flipped")).unwrap();
    let cut = journal.write(&export(Signal::Logs, b"cut short")).unwrap();
    let flipped_path = journal.path(&file_name(flipped.sequence, COMMITTED_SUFFIX));
    let mut bytes = std::fs::read(&flipped_path).unwrap();
    let last = bytes.len() - 1;
    bytes[last] ^= 1;
    std::fs::write(&flipped_path, &bytes).unwrap();
    let cut_path = journal.path(&file_name(cut.sequence, COMMITTED_SUFFIX));
    let bytes = std::fs::read(&cut_path).unwrap();
    std::fs::write(&cut_path, &bytes[..bytes.len() - 3]).unwrap();
    std::fs::write(journal.path(&file_name(9, PARTIAL_SUFFIX)), b"QEDA").unwrap();
    std::fs::write(journal.path("unrelated.txt"), b"left alone").unwrap();
    drop(journal);
    let (journal, recovery) = Journal::open(&folder).unwrap();
    assert_eq!(recovery.entries.len(), 1);
    assert_eq!(recovery.entries[0].sequence, kept.sequence);
    assert_eq!(recovery.corrupt, 1);
    assert_eq!(recovery.torn, 2);
    assert!(!std::path::Path::new(&flipped_path).exists());
    assert!(std::path::Path::new(&journal.path("unrelated.txt")).exists());
    assert_eq!(journal.write(&export(Signal::Logs, b"next")).unwrap().sequence, 10);
}

#[test]
fn leaves_a_file_alone_whose_number_has_no_successor() {
    let folder = scratch_folder("last-number");
    let (journal, _) = Journal::open(&folder).unwrap();
    let last = journal.path(&file_name(u64::MAX, COMMITTED_SUFFIX));
    std::fs::write(&last, b"planted").unwrap();
    std::fs::write(journal.path(&file_name(u64::MAX, PARTIAL_SUFFIX)), b"planted").unwrap();
    drop(journal);
    let (journal, recovery) = Journal::open(&folder).unwrap();
    assert!(recovery.entries.is_empty());
    assert!(std::path::Path::new(&last).exists());
    assert_eq!(journal.write(&export(Signal::Logs, b"next")).unwrap().sequence, 0);
}

#[test]
fn writes_files_only_its_owner_can_read() {
    let folder = scratch_folder("permissions");
    let (journal, _) = Journal::open(&folder).unwrap();
    let entry = journal.write(&export(Signal::Logs, b"private")).unwrap();
    let file_mode = std::fs::metadata(journal.path(&file_name(entry.sequence, COMMITTED_SUFFIX))).unwrap().permissions().mode();
    assert_eq!(file_mode & 0o777, OWNER_ONLY_FILE);
    let folder_mode = std::fs::metadata(&folder).unwrap().permissions().mode();
    assert_eq!(folder_mode & 0o777, OWNER_ONLY_FOLDER);
}

#[test]
fn refuses_records_that_are_not_its_own() {
    assert_eq!(decode_record(b"short").err(), Some(Damage::Torn));
    let mut record = encode_record(Signal::Logs, b"body");
    record[8] = 7;
    assert_eq!(decode_record(&record).err(), Some(Damage::Corrupt));
}
