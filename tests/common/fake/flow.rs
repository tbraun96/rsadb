//! Flow control on one fake-device stream, in both directions, as adbd does it.
//!
//! Without `delayed_ack` every `A_WRTE` waits for an `A_OKAY`. With it (both banners advertise
//! the feature), `A_OPEN`'s arg1 is the opener's receive window in bytes, every `A_OKAY` carries a
//! 4-byte little-endian count of bytes consumed, and a side may write while its credit is above
//! zero (AOSP `adb.cpp`, `sockets.cpp`: `available_send_bytes`).

use bytes::Bytes;
use rsadb::{Error, Result};

/// Device-to-host direction.
pub enum ToHost {
    Legacy { in_flight: bool },
    Delayed { credit: i64 },
}

impl ToHost {
    pub fn new(host_window: Option<u32>) -> Self {
        match host_window {
            None => Self::Legacy { in_flight: false },
            Some(w) => Self::Delayed {
                credit: i64::from(w),
            },
        }
    }

    pub fn can_send(&self) -> bool {
        match self {
            Self::Legacy { in_flight } => !in_flight,
            Self::Delayed { credit } => *credit > 0,
        }
    }

    pub fn sent(&mut self, len: usize) {
        match self {
            Self::Legacy { in_flight } => *in_flight = true,
            Self::Delayed { credit } => *credit -= len as i64,
        }
    }

    /// An `A_OKAY` from the host; its payload must match the negotiated mode.
    pub fn acked(&mut self, payload: &[u8]) -> Result<()> {
        match self {
            Self::Legacy { in_flight } if payload.is_empty() => {
                *in_flight = false;
                Ok(())
            }
            Self::Delayed { credit } if payload.len() == 4 => {
                let n = i32::from_le_bytes([payload[0], payload[1], payload[2], payload[3]]);
                *credit += i64::from(n);
                Ok(())
            }
            _ => Err(Error::protocol(format!(
                "delayed ack mismatch: host OKAY carried {} payload bytes",
                payload.len()
            ))),
        }
    }
}

/// Host-to-device direction: what the device has received and acknowledged.
pub struct FromHost {
    /// The window the device granted, `None` without `delayed_ack`.
    window: Option<u32>,
    received: u64,
    acked: u64,
    /// `A_WRTE`s received since the device last acknowledged any.
    pub writes_since_ack: usize,
}

impl FromHost {
    pub fn new(window: Option<u32>) -> Self {
        Self {
            window,
            received: 0,
            acked: 0,
            writes_since_ack: 0,
        }
    }

    /// Record an `A_WRTE`; fails if the host wrote with no credit left.
    pub fn on_write(&mut self, len: usize) -> Result<()> {
        if let Some(w) = self.window {
            let credit = i64::from(w) + self.acked as i64 - self.received as i64;
            if credit <= 0 {
                return Err(Error::protocol(format!(
                    "host overran the window: {} bytes unacknowledged of {w}",
                    self.received - self.acked
                )));
            }
        }
        self.received += len as u64;
        self.writes_since_ack += 1;
        Ok(())
    }

    /// Acknowledge everything received so far; `None` under `delayed_ack` with nothing pending.
    pub fn ack_all(&mut self) -> Option<Bytes> {
        self.ack(0)
    }

    /// The `A_OKAY` payload to send now, or `None` to keep holding acknowledgements back.
    ///
    /// Legacy: always acknowledge. Delayed: acknowledge in batches of half the window, so a host
    /// that waits for an `A_OKAY` per write stalls while one that keeps its window full does not.
    pub fn ack_now(&mut self) -> Option<Bytes> {
        self.ack(self.window.map_or(0, |w| u64::from(w / 2).max(1)))
    }

    /// Acknowledge what is pending once it reaches `threshold` bytes (at least one).
    fn ack(&mut self, threshold: u64) -> Option<Bytes> {
        let payload = match self.window {
            None => Bytes::new(),
            Some(_) => {
                let pending = self.received - self.acked;
                if pending < threshold.max(1) {
                    return None;
                }
                let n = i32::try_from(pending).unwrap_or(i32::MAX);
                self.acked += n as u64;
                Bytes::copy_from_slice(&n.to_le_bytes())
            }
        };
        self.writes_since_ack = 0;
        Some(payload)
    }
}
