//! `SEND`/`SND2`: pushing a file.
//!
//! File content leaves in batches of [`BATCH_RECORDS`] `DATA` records, each exactly
//! [`RECORD_LEN`] bytes on the wire, so one batch fills one 1 MiB `A_WRTE` (four 256 KiB ones on a
//! legacy device) instead of one message per 64 KiB chunk.

use super::SyncClient;
use super::codec::{self, DATA_MAX, id};
use crate::channel::Channel;
use crate::error::{Error, Result};
use bytes::{BufMut as _, Bytes, BytesMut};
use tokio::io::{AsyncRead, AsyncReadExt as _};

/// Wire size of one full `DATA` record: its 8-byte header and its content.
const RECORD_LEN: usize = DATA_MAX;
/// Content carried by one full record.
const RECORD_DATA: usize = RECORD_LEN - 8;
/// Records per batch: 1 MiB on the wire, the largest payload adbd negotiates.
const BATCH_RECORDS: usize = 16;

impl<C: Channel> SyncClient<C> {
    /// Push `source` to `path` with the given mode bits and mtime.
    pub async fn push<R: AsyncRead + Unpin + Send>(
        &mut self,
        path: &str,
        mode: u32,
        mtime: u32,
        mut source: R,
    ) -> Result<()> {
        if self.features.sendrecv_v2 {
            self.send(codec::request(id::SND2, path)?).await?;
            let mut flags = codec::word(id::SND2, mode).to_vec();
            flags.extend_from_slice(&0u32.to_le_bytes());
            self.send(Bytes::from(flags)).await?;
        } else {
            self.send(codec::request(id::SEND, &format!("{path},{mode}"))?)
                .await?;
        }
        let mut staging = vec![0u8; RECORD_DATA * BATCH_RECORDS];
        loop {
            let n = read_full(&mut source, &mut staging).await?;
            let mut batch = data_records(&staging[..n])?;
            if n < staging.len() {
                batch.extend_from_slice(&codec::word(id::DONE, mtime));
                self.send(batch.freeze()).await?;
                return self.read_status().await;
            }
            self.send(batch.freeze()).await?;
        }
    }
}

/// Frame `content` as `DATA` records of at most [`RECORD_DATA`] bytes each.
fn data_records(content: &[u8]) -> Result<BytesMut> {
    let mut out = BytesMut::with_capacity(content.len() + content.len().div_ceil(RECORD_DATA) * 8);
    for piece in content.chunks(RECORD_DATA) {
        let len = u32::try_from(piece.len()).map_err(|_| Error::protocol("chunk too large"))?;
        out.put_slice(&codec::word(id::DATA, len));
        out.put_slice(piece);
    }
    Ok(out)
}

/// Fill `buf` from `source`; fewer bytes than its length means end of input.
async fn read_full<R: AsyncRead + Unpin>(source: &mut R, buf: &mut [u8]) -> Result<usize> {
    let mut filled = 0;
    while filled < buf.len() {
        match source.read(&mut buf[filled..]).await? {
            0 => break,
            n => filled += n,
        }
    }
    Ok(filled)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_batch_is_exactly_one_mebibyte() {
        let content = vec![7u8; RECORD_DATA * BATCH_RECORDS];
        let batch = data_records(&content).unwrap_or_else(|e| unreachable!("{e}"));
        assert_eq!(batch.len(), 1024 * 1024);
        assert_eq!(&batch[..4], id::DATA);
        assert_eq!(&batch[RECORD_LEN..RECORD_LEN + 4], id::DATA);
    }

    #[test]
    fn short_tail_gets_a_short_record_and_empty_input_none() {
        let batch = data_records(&[1, 2, 3]).unwrap_or_else(|e| unreachable!("{e}"));
        assert_eq!(&batch[..], &[b'D', b'A', b'T', b'A', 3, 0, 0, 0, 1, 2, 3]);
        assert!(
            data_records(&[])
                .unwrap_or_else(|e| unreachable!("{e}"))
                .is_empty()
        );
    }
}
