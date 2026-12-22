use std::fs::logged::Logged;
use std::fs::{DirBuilder, File, OpenOptions, Permissions};
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::sync::atomic::{AtomicU64, Ordering};

use crypto::sha2::{Digest, Sha256};
use otlp::Signal;

use crate::delivery::Export;

const MAGIC: &[u8; 8] = b"QEDACTQ1";
const DIGEST_SIZE: usize = 32;
const HEADER_SIZE: usize = MAGIC.len() + 1 + 8 + DIGEST_SIZE;
const COMMITTED_SUFFIX: &str = ".export";
const PARTIAL_SUFFIX: &str = ".partial";
const SEQUENCE_DIGITS: usize = 20;
const OWNER_ONLY_FILE: u32 = 0o600;
const OWNER_ONLY_FOLDER: u32 = 0o700;

pub struct Journal {
    folder: String,
    next_sequence: AtomicU64,
}

#[derive(Debug)]
pub struct Entry {
    pub sequence: u64,
    pub signal: Signal,
    pub size: u64,
}

pub struct Recovery {
    pub entries: Vec<Entry>,
    pub torn: usize,
    pub corrupt: usize,
}

#[derive(Debug, PartialEq)]
pub enum Damage {
    Torn,
    Corrupt,
}

fn signal_code(signal: Signal) -> u8 {
    match signal {
        Signal::Traces => 0,
        Signal::Logs => 1,
        Signal::Metrics => 2,
    }
}

fn signal_from_code(code: u8) -> Option<Signal> {
    match code {
        0 => Some(Signal::Traces),
        1 => Some(Signal::Logs),
        2 => Some(Signal::Metrics),
        _ => None,
    }
}

fn record_digest(signal_code: u8, payload: &[u8]) -> Vec<u8> {
    let mut hasher = Sha256::new();
    hasher.update(&[signal_code]);
    hasher.update(&(payload.len() as u64).to_le_bytes());
    hasher.update(payload);
    hasher.finish()
}

fn encode_record(export: &Export) -> Vec<u8> {
    let code = signal_code(export.signal);
    let mut record = Vec::with_capacity(HEADER_SIZE + export.gzipped_body.len());
    record.extend_from_slice(MAGIC);
    record.push(code);
    record.extend_from_slice(&(export.gzipped_body.len() as u64).to_le_bytes());
    record.extend_from_slice(&record_digest(code, &export.gzipped_body));
    record.extend_from_slice(&export.gzipped_body);
    record
}

fn decode_record(record: &[u8]) -> Result<Export, Damage> {
    if record.len() < HEADER_SIZE || &record[..MAGIC.len()] != MAGIC {
        return Err(Damage::Torn);
    }
    let code = record[MAGIC.len()];
    let length_start = MAGIC.len() + 1;
    let mut length_bytes = [0u8; 8];
    length_bytes.copy_from_slice(&record[length_start..length_start + 8]);
    let length = u64::from_le_bytes(length_bytes);
    let payload = &record[HEADER_SIZE..];
    if payload.len() as u64 != length {
        return Err(Damage::Torn);
    }
    let stored_digest = &record[length_start + 8..HEADER_SIZE];
    let signal = signal_from_code(code).ok_or(Damage::Corrupt)?;
    if record_digest(code, payload) != stored_digest {
        return Err(Damage::Corrupt);
    }
    Ok(Export { signal, gzipped_body: payload.to_vec() })
}

fn file_name(sequence: u64, suffix: &str) -> String {
    format!("{sequence:0width$}{suffix}", width = SEQUENCE_DIGITS)
}

fn sequence_of(name: &str, suffix: &str) -> Option<u64> {
    let digits = name.strip_suffix(suffix)?;
    if digits.len() != SEQUENCE_DIGITS || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

fn describe(path: &str, error: std::io::Error) -> String {
    format!("{path}: {error}")
}

impl Journal {
    pub fn open(folder: &str) -> Result<(Journal, Recovery), String> {
        DirBuilder::new().recursive(true).mode(OWNER_ONLY_FOLDER).create(folder).map_err(|error| describe(folder, error))?;
        let journal = Journal { folder: folder.trim_end_matches('/').to_string(), next_sequence: AtomicU64::new(0) };
        let recovery = journal.recover()?;
        journal.prove_writable()?;
        Ok((journal, recovery))
    }

    fn path(&self, name: &str) -> String {
        format!("{}/{name}", self.folder)
    }

    fn recover(&self) -> Result<Recovery, String> {
        let mut recovery = Recovery { entries: Vec::new(), torn: 0, corrupt: 0 };
        let mut highest_sequence = None;
        let listing = std::fs::read_dir(&self.folder).map_err(|error| describe(&self.folder, error))?;
        for item in listing {
            let item = item.map_err(|error| describe(&self.folder, error))?;
            let name = item.file_name().to_string_lossy().to_string();
            if let Some(sequence) = sequence_of(&name, PARTIAL_SUFFIX) {
                highest_sequence = highest_sequence.max(Some(sequence));
                self.discard(&name);
                recovery.torn += 1;
                continue;
            }
            let Some(sequence) = sequence_of(&name, COMMITTED_SUFFIX) else {
                continue;
            };
            highest_sequence = highest_sequence.max(Some(sequence));
            let path = self.path(&name);
            let record = std::fs::read(&path).map_err(|error| describe(&path, error))?;
            match decode_record(&record) {
                Ok(export) => recovery.entries.push(Entry { sequence, signal: export.signal, size: export.gzipped_body.len() as u64 }),
                Err(damage) => {
                    self.discard(&name);
                    match damage {
                        Damage::Torn => recovery.torn += 1,
                        Damage::Corrupt => recovery.corrupt += 1,
                    }
                }
            }
        }
        recovery.entries.sort_by_key(|entry| entry.sequence);
        self.next_sequence.store(highest_sequence.map_or(0, |highest| highest + 1), Ordering::SeqCst);
        Ok(recovery)
    }

    fn prove_writable(&self) -> Result<(), String> {
        let probe = self.path(".writable");
        std::fs::write(&probe, b"").map_err(|error| describe(&probe, error))?;
        std::fs::remove_file(&probe).map_err(|error| describe(&probe, error))
    }

    fn discard(&self, name: &str) {
        let _ = std::fs::remove_file(self.path(name));
    }

    fn sync_folder(&self) -> std::io::Result<()> {
        let mut folder = File::open(&self.folder)?;
        Logged::sync_all(&mut folder)
    }

    pub fn write(&self, export: &Export) -> std::io::Result<Entry> {
        let sequence = self.next_sequence.fetch_add(1, Ordering::SeqCst);
        let partial = self.path(&file_name(sequence, PARTIAL_SUFFIX));
        let written = (|| {
            let mut file = OpenOptions::new().write(true).create_new(true).mode(OWNER_ONLY_FILE).open(&partial)?;
            file.set_permissions(Permissions::from_mode(OWNER_ONLY_FILE))?;
            file.write_all(&encode_record(export))?;
            Logged::sync_all(&mut file)?;
            std::fs::rename(&partial, self.path(&file_name(sequence, COMMITTED_SUFFIX)))?;
            self.sync_folder()
        })();
        if let Err(error) = written {
            let _ = std::fs::remove_file(&partial);
            return Err(error);
        }
        Ok(Entry { sequence, signal: export.signal, size: export.gzipped_body.len() as u64 })
    }

    pub fn read(&self, entry: &Entry) -> Result<Export, Damage> {
        let record = std::fs::read(self.path(&file_name(entry.sequence, COMMITTED_SUFFIX))).map_err(|_| Damage::Torn)?;
        decode_record(&record)
    }

    pub fn remove(&self, entry: &Entry) {
        self.discard(&file_name(entry.sequence, COMMITTED_SUFFIX));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch_folder(name: &str) -> String {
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
        let mut record = encode_record(&export(Signal::Logs, b"body"));
        record[MAGIC.len()] = 7;
        assert_eq!(decode_record(&record).err(), Some(Damage::Corrupt));
    }
}
