//! The fake device's side of `A_CNXN` / `A_AUTH`.

use super::Shared;
use rand::RngCore as _;
use rsadb::auth::{pubkey, verify_token};
use rsadb::session::Banner;
use rsadb::transport::Transport;
use rsadb::wire::{AUTH_RSAPUBLICKEY, AUTH_SIGNATURE, AUTH_TOKEN, Command, Message};
use rsadb::{Error, Result};

/// The host's banner, or `None` when the session must not proceed (TLS requested, key never
/// accepted).
pub async fn handshake<T: Transport>(shared: &Shared, transport: &mut T) -> Result<Option<Banner>> {
    let config = &shared.config;
    let cnxn = transport.recv().await?;
    shared.received.lock().unwrap().push(cnxn.clone());
    if cnxn.command != Command::Connect {
        return Err(Error::protocol("expected CNXN first"));
    }
    if config.request_tls {
        transport
            .send(Message::empty(Command::StartTls, 1, 0))
            .await?;
        return Ok(None);
    }
    if config.require_auth {
        let mut token = [0u8; 20];
        rand::rngs::OsRng.fill_bytes(&mut token);
        transport
            .send(Message::new(Command::Auth, AUTH_TOKEN, 0, token.to_vec()))
            .await?;
        let sig = transport.recv().await?;
        shared.received.lock().unwrap().push(sig.clone());
        let trusted = sig.command == Command::Auth
            && sig.arg0 == AUTH_SIGNATURE
            && config
                .trusted
                .iter()
                .any(|k| verify_token(k, &token, &sig.payload).is_ok());
        if !trusted {
            rand::rngs::OsRng.fill_bytes(&mut token);
            transport
                .send(Message::new(Command::Auth, AUTH_TOKEN, 0, token.to_vec()))
                .await?;
            let offer = transport.recv().await?;
            shared.received.lock().unwrap().push(offer.clone());
            if offer.command != Command::Auth || offer.arg0 != AUTH_RSAPUBLICKEY {
                return Err(Error::protocol("expected RSAPUBLICKEY"));
            }
            let line = String::from_utf8_lossy(&offer.payload)
                .trim_end_matches('\0')
                .to_owned();
            let key = pubkey::decode_line(&line)?;
            if !config.accept_new_keys {
                // The user never taps "Allow": stay silent until the host gives up.
                let _ = transport.recv().await;
                return Ok(None);
            }
            *shared.accepted_key.lock().unwrap() = Some(key);
        }
    }
    transport
        .send(Message::new(
            Command::Connect,
            config.version,
            config.max_payload,
            config.banner.to_wire(),
        ))
        .await?;
    Ok(Some(Banner::parse(&String::from_utf8_lossy(&cnxn.payload))))
}
