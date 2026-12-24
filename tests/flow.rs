//! ADB flow control: windowed writes with `delayed_ack`, one write at a time without it.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use common::fake::{self, FakeConfig, FakeDevice, big_file};
use common::host_key;
use rsadb::wire::{Command, INITIAL_DELAYED_ACK_BYTES, LEGACY_MAX_PAYLOAD, MAX_PAYLOAD};
use rsadb::{Device, Session};
use std::time::Duration;

/// Far longer than any of these transfers takes; a host stuck waiting for an ack hits it.
const DEADLINE: Duration = Duration::from_secs(20);

async fn connect(config: FakeConfig) -> (FakeDevice, Device<Session>) {
    let (fake, transport) = fake::spawn(config);
    let session = Session::connect(transport, host_key(), Duration::from_secs(5))
        .await
        .unwrap();
    (fake, Device::new(session))
}

/// 2 MiB with a recognisable pattern.
fn payload() -> Vec<u8> {
    (0..2 * 1024 * 1024u32)
        .map(|i| (i.wrapping_mul(7) % 253) as u8)
        .collect()
}

async fn push_and_check(fake: &FakeDevice, device: &Device<Session>, data: &[u8]) {
    tokio::time::timeout(
        DEADLINE,
        device.push_bytes(data, "/sdcard/p.bin", 0o100_644, 1),
    )
    .await
    .expect("push stalled: the host waited for an ack the device holds back")
    .unwrap();
    assert_eq!(
        fake.shared.fs.lock().unwrap().read("/sdcard/p.bin"),
        Some(data)
    );
}

#[tokio::test]
async fn delayed_ack_keeps_many_writes_in_flight() {
    // The device acknowledges only once half its 512 KiB grant has arrived.
    let (fake, device) = connect(FakeConfig::delayed_ack(host_key(), 512 * 1024)).await;
    push_and_check(&fake, &device, &payload()).await;
    let in_flight = *fake.shared.max_writes_in_flight.lock().unwrap();
    assert!(in_flight > 1, "only {in_flight} WRTE in flight at once");
}

#[tokio::test]
async fn delayed_ack_never_overruns_the_window() {
    // A grant smaller than two sync chunks, acknowledged only once the host goes quiet: a host
    // that writes past its credit is caught, one that waits for credit gets it.
    let mut config = FakeConfig::delayed_ack(host_key(), 100_000);
    config.hold_okay = Some(Duration::from_millis(20));
    let (fake, device) = connect(config).await;
    push_and_check(&fake, &device, &payload()).await;
}

#[tokio::test]
async fn delayed_ack_open_offers_a_window_and_reads_acknowledge_bytes() {
    let (fake, device) = connect(FakeConfig::delayed_ack(host_key(), 512 * 1024)).await;
    let pulled = tokio::time::timeout(DEADLINE, device.pull_bytes("/sdcard/big.bin"))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(pulled, big_file());
    let opens_offer_window = |received: &[rsadb::wire::Message]| {
        let opens: Vec<_> = received
            .iter()
            .filter(|m| m.command == Command::Open)
            .collect();
        !opens.is_empty() && opens.iter().all(|m| m.arg1 == INITIAL_DELAYED_ACK_BYTES)
    };
    // Every OKAY the host sent counts bytes (the fake rejects any that does not); together they
    // come to every byte the device wrote. They leave after the data is read, so wait for them.
    let acked = || -> u64 {
        fake.shared
            .received
            .lock()
            .unwrap()
            .iter()
            .filter(|m| m.command == Command::Okay)
            .map(|m| u64::from(u32::from_le_bytes(m.payload[..4].try_into().unwrap())))
            .sum()
    };
    let wire_len = big_file().len() as u64;
    tokio::time::timeout(DEADLINE, async {
        while acked() < wire_len {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("acked only {} of {wire_len} bytes", acked()));
    assert!(opens_offer_window(&fake.shared.received.lock().unwrap()));
}

#[tokio::test]
async fn without_delayed_ack_each_write_waits_for_its_okay() {
    let mut config = FakeConfig::trusting(host_key());
    config.hold_okay = Some(Duration::from_millis(20));
    let (fake, device) = connect(config).await;
    push_and_check(&fake, &device, &big_file()).await;
    let received = fake.shared.received.lock().unwrap();
    assert!(
        received
            .iter()
            .filter(|m| m.command == Command::Open)
            .all(|m| m.arg1 == 0),
        "OPEN offered a window to a device without delayed_ack"
    );
    assert!(
        received
            .iter()
            .filter(|m| m.command == Command::Okay)
            .all(|m| m.payload.is_empty())
    );
}

#[tokio::test]
async fn push_fills_each_write_to_the_negotiated_payload() {
    for (config, limit) in [
        (FakeConfig::delayed_ack(host_key(), 512 * 1024), MAX_PAYLOAD),
        (FakeConfig::trusting(host_key()), MAX_PAYLOAD),
        (FakeConfig::legacy(), LEGACY_MAX_PAYLOAD),
    ] {
        let (fake, device) = connect(config).await;
        let data = payload();
        push_and_check(&fake, &device, &data).await;
        let received = fake.shared.received.lock().unwrap();
        let writes: Vec<usize> = received
            .iter()
            .filter(|m| m.command == Command::Write)
            .map(|m| m.payload.len())
            .collect();
        let full = writes.iter().filter(|&&n| n == limit as usize).count();
        // 2 MiB of content is a little over 2 MiB on the wire: every write but the last few is full.
        assert!(
            full >= data.len() / limit as usize - 1,
            "{full} full writes of {limit} among {writes:?}"
        );
    }
}
