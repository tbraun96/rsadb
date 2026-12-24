//! The fake device's protocol engine: handshake, then stream multiplexing.

use super::Shared;
use super::flow::{FromHost, ToHost};
use super::services::{self, ServiceHandler};
use bytes::Bytes;
use rsadb::transport::{Transport, WireConfig};
use rsadb::wire::{Command, LEGACY_MAX_PAYLOAD, Message};
use rsadb::{Error, Result};
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

struct DeviceStream {
    host_id: u32,
    handler: Box<dyn ServiceHandler>,
    queue: VecDeque<Bytes>,
    to_host: ToHost,
    from_host: FromHost,
}

pub async fn run<T: Transport>(shared: Arc<Shared>, mut transport: T) -> Result<()> {
    transport.configure(WireConfig::INITIAL);
    let Some(host_banner) = super::handshake::handshake(&shared, &mut transport).await? else {
        return Ok(());
    };
    let config = &shared.config;
    // Both banners must carry the feature, as `CanUseFeature` requires in AOSP.
    let delayed_ack = config
        .delayed_ack_window
        .filter(|_| host_banner.has_feature("delayed_ack"));
    let limit = if config.max_payload == 0 {
        LEGACY_MAX_PAYLOAD
    } else {
        config.max_payload
    };
    transport.configure(WireConfig::negotiated(config.version, limit));
    let max_payload = limit as usize;
    let mut streams: HashMap<u32, DeviceStream> = HashMap::new();
    let mut next_id = 100u32;
    // `FakeConfig::hold_okay`: the stream whose acknowledgement the device is holding back.
    let mut held: Option<u32> = None;
    loop {
        let next = match (held, config.hold_okay) {
            (Some(id), Some(hold)) => match tokio::time::timeout(hold, transport.recv()).await {
                Err(_) => {
                    held = None;
                    release(&mut transport, &mut streams, id).await?;
                    continue;
                }
                Ok(next) => {
                    if delayed_ack.is_none() {
                        let early_write = next
                            .as_ref()
                            .is_ok_and(|m| m.command == Command::Write && m.arg1 == id);
                        if early_write {
                            return Err(Error::protocol(
                                "host sent WRTE before the OKAY for the last",
                            ));
                        }
                        held = None;
                        release(&mut transport, &mut streams, id).await?;
                    }
                    next
                }
            },
            _ => transport.recv().await,
        };
        let msg = match next {
            Ok(msg) => msg,
            Err(Error::Disconnected) => return Ok(()),
            Err(e) => return Err(e),
        };
        shared.received.lock().unwrap().push(msg.clone());
        let (host_id, dev_id) = (msg.arg0, msg.arg1);
        match msg.command {
            Command::Open => {
                let service = String::from_utf8_lossy(&msg.payload)
                    .trim_end_matches('\0')
                    .to_owned();
                // adbd refuses an OPEN whose arg1 disagrees with the negotiated mode.
                let host_window = (msg.arg1 != 0).then_some(msg.arg1);
                let handler = if host_window.is_some() == delayed_ack.is_some() {
                    services::open(&shared, &service)
                } else {
                    None
                };
                match handler {
                    Some(mut handler) => {
                        let id = next_id;
                        next_id += 1;
                        let grant = delayed_ack
                            .map(|w| Bytes::copy_from_slice(&w.to_le_bytes()))
                            .unwrap_or_default();
                        transport
                            .send(Message::new(Command::Okay, id, host_id, grant))
                            .await?;
                        let queue = chunked(handler.on_open(), max_payload);
                        streams.insert(
                            id,
                            DeviceStream {
                                host_id,
                                handler,
                                queue,
                                to_host: ToHost::new(host_window),
                                from_host: FromHost::new(delayed_ack),
                            },
                        );
                        pump(&mut transport, &mut streams, id).await?;
                    }
                    None => {
                        transport
                            .send(Message::empty(Command::Close, 0, host_id))
                            .await?
                    }
                }
            }
            Command::Write => {
                if let Some(stream) = streams.get_mut(&dev_id) {
                    stream.from_host.on_write(msg.payload.len())?;
                    {
                        let mut max = shared.max_writes_in_flight.lock().unwrap();
                        *max = (*max).max(stream.from_host.writes_since_ack);
                    }
                    if config.hold_okay.is_some() {
                        held = Some(dev_id);
                    } else if let Some(payload) = stream.from_host.ack_now() {
                        transport
                            .send(Message::new(Command::Okay, dev_id, host_id, payload))
                            .await?;
                    }
                    let replies = stream.handler.on_data(&msg.payload);
                    stream.queue.extend(chunked(replies, max_payload));
                    // adbd acknowledges a write before the service's CLSE can follow it.
                    if stream.handler.finished() && held.take().is_some() {
                        release(&mut transport, &mut streams, dev_id).await?;
                    }
                    pump(&mut transport, &mut streams, dev_id).await?;
                }
            }
            Command::Okay => {
                if let Some(stream) = streams.get_mut(&dev_id) {
                    stream.to_host.acked(&msg.payload)?;
                    pump(&mut transport, &mut streams, dev_id).await?;
                }
            }
            Command::Close => {
                streams.remove(&dev_id);
            }
            other => return Err(Error::protocol(format!("fake device got {other}"))),
        }
    }
}

/// Send the acknowledgement a held-back stream is owed: everything received so far.
async fn release<T: Transport>(
    transport: &mut T,
    streams: &mut HashMap<u32, DeviceStream>,
    id: u32,
) -> Result<()> {
    let Some(stream) = streams.get_mut(&id) else {
        return Ok(());
    };
    if let Some(payload) = stream.from_host.ack_all() {
        transport
            .send(Message::new(Command::Okay, id, stream.host_id, payload))
            .await?;
    }
    Ok(())
}

fn chunked(replies: Vec<Bytes>, max: usize) -> VecDeque<Bytes> {
    replies
        .into_iter()
        .flat_map(|mut b| {
            let mut parts = Vec::new();
            while b.len() > max {
                parts.push(b.split_to(max));
            }
            parts.push(b);
            parts
        })
        .filter(|b| !b.is_empty())
        .collect()
}

async fn pump<T: Transport>(
    transport: &mut T,
    streams: &mut HashMap<u32, DeviceStream>,
    id: u32,
) -> Result<()> {
    let Some(stream) = streams.get_mut(&id) else {
        return Ok(());
    };
    while stream.to_host.can_send() {
        let Some(chunk) = stream.queue.pop_front() else {
            break;
        };
        stream.to_host.sent(chunk.len());
        let host_id = stream.host_id;
        let close = stream.queue.is_empty()
            && stream.handler.finished()
            && stream.handler.close_without_ack();
        transport
            .send(Message::new(Command::Write, id, host_id, chunk))
            .await?;
        if close {
            streams.remove(&id);
            transport
                .send(Message::empty(Command::Close, id, host_id))
                .await?;
            return Ok(());
        }
    }
    if stream.queue.is_empty() && stream.to_host.can_send() && stream.handler.finished() {
        let host_id = stream.host_id;
        streams.remove(&id);
        transport
            .send(Message::empty(Command::Close, id, host_id))
            .await?;
    }
    Ok(())
}
