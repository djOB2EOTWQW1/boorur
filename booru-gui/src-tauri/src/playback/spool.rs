//! Private playback keeps the unfinished block and a per-playback key in RAM.
//! Only authenticated ciphertext reaches the unlinked temporary file.
use ring::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use std::{fs::File, io, os::unix::fs::FileExt};

const BLOCK: usize = 64 * 1024;
const RECORD: usize = BLOCK + 16;

pub(super) struct Private {
    key: LessSafeKey,
    blocks: u64,
    tail: Vec<u8>,
}

fn nonce(index: u64) -> Nonce {
    let mut bytes = [0; 12];
    bytes[4..].copy_from_slice(&index.to_be_bytes());
    Nonce::assume_unique_for_key(bytes)
}

impl Private {
    pub fn new() -> io::Result<Self> {
        let mut bytes = [0; 32];
        getrandom::fill(&mut bytes).map_err(|_| io::ErrorKind::Other)?;
        let key = UnboundKey::new(&AES_256_GCM, &bytes).map_err(|_| io::ErrorKind::Other)?;
        Ok(Self {
            key: LessSafeKey::new(key),
            blocks: 0,
            tail: Vec::with_capacity(RECORD),
        })
    }

    pub fn append(&mut self, file: &File, mut src: &[u8]) -> io::Result<()> {
        while !src.is_empty() {
            let count = src.len().min(BLOCK - self.tail.len());
            self.tail.extend_from_slice(&src[..count]);
            src = &src[count..];
            if self.tail.len() == BLOCK {
                // A fresh key for each stream and a single append-only writer.
                let index = self.blocks;
                self.blocks += 1;
                self.key
                    .seal_in_place_append_tag(nonce(index), Aad::empty(), &mut self.tail)
                    .map_err(|_| io::ErrorKind::InvalidData)?;
                file.write_all_at(&self.tail, index * RECORD as u64)?;
                self.tail.clear();
            }
        }
        Ok(())
    }

    pub fn read(&self, file: &File, position: usize, dest: &mut [u8]) -> io::Result<usize> {
        let index = (position / BLOCK) as u64;
        let offset = position % BLOCK;
        let mut record;
        let bytes = if index == self.blocks {
            self.tail.as_slice()
        } else {
            record = vec![0; RECORD];
            file.read_exact_at(&mut record, index * RECORD as u64)?;
            self.key
                .open_in_place(nonce(index), Aad::empty(), &mut record)
                .map_err(|_| io::ErrorKind::InvalidData)?
        };
        let src = bytes.get(offset..).ok_or(io::ErrorKind::UnexpectedEof)?;
        let count = dest.len().min(src.len());
        dest[..count].copy_from_slice(&src[..count]);
        Ok(count)
    }
}

#[test]
fn private_spool_seeks_across_blocks_and_rejects_modified_data() {
    let mut spool = Private::new().unwrap();
    let file = tempfile::tempfile().unwrap();
    let src = vec![0xab; BLOCK * 3 + 137];
    for part in src.chunks(7813) {
        spool.append(&file, part).unwrap();
    }
    assert_eq!(spool.tail.len(), 137);
    let mut buf = vec![0; 32];
    for offset in [BLOCK * 3 + 12, BLOCK * 2 + 21, BLOCK - 1, 0] {
        let n = spool.read(&file, offset, &mut buf).unwrap();
        assert_eq!(&buf[..n], &src[offset..offset + n]);
    }
    file.read_exact_at(&mut buf, 0).unwrap();
    assert_ne!(buf, src[..32]);
    buf[0] ^= 1;
    file.write_all_at(&buf, 0).unwrap();
    assert!(spool.read(&file, 0, &mut buf).is_err());
}
