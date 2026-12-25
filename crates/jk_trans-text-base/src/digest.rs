use std::hash::{BuildHasher, Hasher};
use std::io::{self, Read};

use crate::fast_hash::FixedState;

type FoldHasher = <FixedState as BuildHasher>::Hasher;

const LOW_SEED: u64 = 0x9e37_79b9_7f4a_7c15;
const HIGH_SEED: u64 = 0xc2b2_ae3d_27d4_eb4f;
pub const DIGEST_BYTES: usize = 16;
const READ_CHUNK_BYTES: usize = 1 << 20;

pub type Digest = [u8; DIGEST_BYTES];

pub struct DigestBuilder {
    low: FoldHasher,
    high: FoldHasher,
}

impl Default for DigestBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl DigestBuilder {
    pub fn new() -> Self {
        Self {
            low: FixedState::with_seed(LOW_SEED).build_hasher(),
            high: FixedState::with_seed(HIGH_SEED).build_hasher(),
        }
    }

    pub fn write(&mut self, bytes: &[u8]) {
        self.low.write(bytes);
        self.high.write(bytes);
    }

    pub fn write_length(&mut self, length: usize) {
        self.write(&(length as u64).to_le_bytes());
    }

    pub fn write_framed(&mut self, bytes: &[u8]) {
        self.write_length(bytes.len());
        self.write(bytes);
    }

    pub fn write_stream(&mut self, reader: &mut impl Read) -> io::Result<()> {
        let mut chunk = vec![0_u8; READ_CHUNK_BYTES];
        let mut total = 0;
        loop {
            let filled = fill_chunk(reader, &mut chunk)?;
            self.write(&chunk[..filled]);
            total += filled;
            if filled < chunk.len() {
                break;
            }
        }
        self.write_length(total);
        Ok(())
    }

    pub fn finish(&self) -> Digest {
        let mut digest = [0_u8; DIGEST_BYTES];
        let (low, high) = digest.split_at_mut(DIGEST_BYTES / 2);
        low.copy_from_slice(&self.low.finish().to_le_bytes());
        high.copy_from_slice(&self.high.finish().to_le_bytes());
        digest
    }
}

fn fill_chunk(reader: &mut impl Read, chunk: &mut [u8]) -> io::Result<usize> {
    let mut filled = 0;
    while filled < chunk.len() {
        match reader.read(&mut chunk[filled..]) {
            Ok(0) => break,
            Ok(read) => filled += read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    Ok(filled)
}

pub fn content_digest(bytes: &[u8]) -> Digest {
    let mut digest = DigestBuilder::new();
    digest.write_framed(bytes);
    digest.finish()
}
