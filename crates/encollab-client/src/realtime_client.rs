use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use futures_util::{SinkExt, StreamExt};
use rustls::pki_types::ServerName;
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use tokio_rustls::TlsConnector;
use tokio_tungstenite::tungstenite::Message;
use tracing::{debug, info, warn};

use encollab_crypto::{aead_decrypt, from_cbor, to_cbor, Hash32, TeamId};
use encollab_proto::{RealtimeClientFrame, RealtimeServerFrame, SpaceId};

use crate::engine::{ClientEngine, EphemeralMessageView};

/// Active PQ-hybrid mTLS WebSocket handle for realtime event push & RAM-only ephemeral chat.
#[derive(Clone)]
pub struct RealtimeHandle {
    tx: mpsc::UnboundedSender<RealtimeClientFrame>,
    /// Maps `(TeamId, room_hash) -> plaintext room_name` strictly in RAM for decrypting inbound frames.
    joined_rooms: Arc<Mutex<HashMap<(TeamId, Hash32), String>>>,
    /// Tracks revoked teams reported live by the server.
    revoked_teams: Arc<Mutex<Vec<TeamId>>>,
    task: Arc<Mutex<Option<tokio::task::JoinHandle<()>>>>,
}

impl RealtimeHandle {
    /// Connect to `encollab-server`'s `/v1/ws` over PQ-hybrid TLS 1.3 + mTLS (HTTP/1.1 ALPN).
    pub async fn connect(engine: ClientEngine) -> anyhow::Result<Self> {
        let base_url = engine.transport.base_url().to_string();
        let uri: hyper::Uri = base_url.parse()?;
        let host = uri
            .host()
            .ok_or_else(|| anyhow::anyhow!("server url missing host"))?
            .to_string();
        let port = uri.port_u16().unwrap_or(8443);

        // Clone TLS config and force HTTP/1.1 ALPN for WebSocket upgrade over TLS 1.3 PQ-hybrid mTLS.
        let mut tls_cfg = (*engine.transport.tls_config_arc()).clone();
        tls_cfg.alpn_protocols = vec![b"http/1.1".to_vec()];
        let connector = TlsConnector::from(Arc::new(tls_cfg));

        let host_header = host.trim_matches(|c| c == '[' || c == ']');
        let connect_target = if host_header.contains(':') {
            format!("[{host_header}]:{port}")
        } else {
            format!("{host_header}:{port}")
        };
        let tcp = TcpStream::connect(&connect_target).await?;
        let server_name = ServerName::try_from(host_header.to_string())?;
        let tls_stream = connector.connect(server_name, tcp).await?;

        let ws_url = format!("wss://{connect_target}/v1/ws");
        let (ws_stream, _resp) = tokio_tungstenite::client_async(ws_url, tls_stream).await?;
        let (mut ws_tx, mut ws_rx) = ws_stream.split();

        let (tx, mut rx) = mpsc::unbounded_channel::<RealtimeClientFrame>();
        let joined_rooms: Arc<Mutex<HashMap<(TeamId, Hash32), String>>> =
            Arc::new(Mutex::new(HashMap::new()));
        let revoked_teams: Arc<Mutex<Vec<TeamId>>> = Arc::new(Mutex::new(Vec::new()));

        let rooms_rx = joined_rooms.clone();
        let revoked_rx = revoked_teams.clone();
        let engine_rx = engine.clone();
        let tx_sub = tx.clone();

        let join_handle = tokio::spawn(async move {
            let connection = Arc::new(());
            let writer = tokio::spawn(async move {
                loop {
                    let frame = match tokio::time::timeout(std::time::Duration::from_secs(90), rx.recv()).await {
                        Ok(frame) => frame,
                        Err(_) => {
                            if ws_tx.send(Message::Ping(Vec::new().into())).await.is_err() { break; }
                            continue;
                        }
                    };
                    let Some(frame) = frame else { break; };
                    debug!("sending frame to server");
                    if let Ok(bytes) = to_cbor(&frame) {
                        if ws_tx.send(Message::Binary(bytes.into())).await.is_err() {
                            break;
                        }
                    }
                }
            });

            // Closing the reader must also close its writer, even on task cancellation.
            struct Writer(tokio::task::JoinHandle<()>);
            impl Drop for Writer {
                fn drop(&mut self) { self.0.abort(); }
            }
            let _writer = Writer(writer);
            let mut delivered = std::collections::VecDeque::with_capacity(256);
            loop {
                let next = match tokio::time::timeout(std::time::Duration::from_secs(210), ws_rx.next()).await {
                    Ok(next) => next,
                    Err(_) => break,
                };
                let Some(Ok(msg)) = next else { break; };
                let Message::Binary(data) = msg else {
                    continue;
                };
                let Ok(frame) = from_cbor::<RealtimeServerFrame>(&data) else {
                    break;
                };
                debug!("received realtime frame {:?}", std::mem::discriminant(&frame));
                match frame {
                    RealtimeServerFrame::SpaceReady { space_id, seq, hash, team_head } => {
                        if let Err(e) = engine_rx.space_ready(space_id, seq, hash, team_head, &connection).await {
                            engine_rx.forget_live(space_id);
                            warn!("subscription recovery failed: {e}");
                            break;
                        }
                        if let SpaceId::Team(tid) = space_id {
                            join_team_channels_now(&tx_sub, &rooms_rx, &engine_rx, tid).await;
                        }
                    }
                    RealtimeServerFrame::GitRefChanged { head, team_hash } => {
                        let team = head.team_id;
                        if let Err(e) = engine_rx.receive_git_head(*head, &team_hash).await {
                            engine_rx.invalidate_refs(team);
                            warn!("invalid Git update: {e}");
                        }
                    }
                    RealtimeServerFrame::NewEvent { event, previous_hash, team_hash } => {
                        let space_str = event.header.space_id.as_str_id();
                        let author_uid = event.header.author_user_id;
                        match engine_rx.receive_committed(&event, &previous_hash, team_hash.as_deref()).await {
                            Ok((applied, payload_opt)) => {
                                if applied {
                                    if let Some(encollab_proto::EventPayload::ChannelCreate {
                                        channel_id,
                                        ..
                                    }) = payload_opt.as_ref()
                                    {
                                        if let SpaceId::Team(team_id) = event.header.space_id {
                                            let _ = join_one_channel(
                                                &tx_sub, &rooms_rx, &engine_rx, team_id, channel_id,
                                            )
                                            .await;
                                        }
                                    }
                                }
                                if let (true, Some(payload)) = (applied, payload_opt) {
                                    engine_rx.push_projection(event.header.space_id, &payload, author_uid,
                                        event.header.hlc.wall_ms);
                                }
                            }
                            Err(e) => {
                                engine_rx.forget_live(event.header.space_id);
                                if e.is::<rusqlite::Error>() || e.is::<crate::transport::TransportError>() {
                                    warn!("retrying interrupted delivery on reconnect: {e}");
                                    break;
                                }
                                warn!("realtime rejected invalid event: {}", e);
                                let _ = engine_rx.db.record_security_alert(
                                    &space_str,
                                    &format!("Realtime rejected event seq={}: {}", event.seq, e),
                                );
                                engine_rx.notify_ui("alert", &space_str);
                            }
                        }
                    }
                    RealtimeServerFrame::TeamMembershipChanged { team_id, .. } => {
                        let space = SpaceId::Team(team_id);
                        engine_rx.forget_live(space);
                        let _ =
                            tx_sub.send(RealtimeClientFrame::SubscribeSpace { space_id: space });
                        if let Err(e) = engine_rx.sync_space(space).await {
                            warn!(
                                "failed to auto-sync team {} after membership change: {}",
                                team_id, e
                            );
                            let _ = engine_rx.refresh_team(&team_id).await;
                        }
                        join_team_channels_now(&tx_sub, &rooms_rx, &engine_rx, team_id).await;
                        let _ = engine_rx.list_my_teams().await;
                        engine_rx.notify_ui("membership_changed", &team_id.encode());
                    }
                    RealtimeServerFrame::TeamAccessRevoked { team_id } => {
                        info!("live notification: access revoked for team {}", team_id);
                        engine_rx.forget_live(SpaceId::Team(team_id));
                        engine_rx.invalidate_file_cache(SpaceId::Team(team_id)).await;
                        revoked_rx.lock().unwrap().push(team_id);
                        // Wipe any RAM-only ephemeral chat buffers for this team
                        let room_names: Vec<String> = rooms_rx
                            .lock()
                            .unwrap()
                            .iter()
                            .filter(|((t, _), _)| *t == team_id)
                            .map(|(_, name)| name.clone())
                            .collect();
                        for r in room_names {
                            engine_rx.wipe_ephemeral_room(team_id, &r);
                        }
                        let _ = engine_rx.list_my_teams().await;
                        engine_rx.notify_ui("team_revoked", &team_id.encode());
                    }
                    RealtimeServerFrame::DirectDelivery { delivery } => {
                        use crate::engine::DirectAction;
                        let me = engine_rx.user_id();
                        let d = *delivery;
                        let id = d.receipt.id;
                        if delivered.contains(&id) { continue; }
                        let peer = if d.sender == me { d.recipient } else { d.sender };
                        let body = match engine_rx.verify_direct_delivery(&d).await {
                            Ok(body) => body,
                            Err(e) => {
                                warn!("direct record {id} verification failed: {e}");
                                continue;
                            }
                        };
                        if delivered.len() == 256 { delivered.pop_front(); }
                        delivered.push_back(id);
                        let row = body.ui_row(id, d.sender);
                        if d.profile {
                            engine_rx.notify_ui_payload("profile_changed", &peer.encode(), Some(row.to_string()));
                            continue;
                        }
                        let alert = d.sender != me && matches!(&body.action,
                            None | Some(DirectAction::Reply { .. } | DirectAction::React { added: true, .. }));
                        let parent = match &body.action {
                            Some(DirectAction::Reply { target, .. }) => Some(format!("dm-{target}")),
                            _ => None,
                        };
                        let snippet = match &body.action {
                            Some(DirectAction::React { emoji, .. }) => format!("Reacted {emoji}"),
                            _ if body.text.is_empty() => "Attachment".to_owned(),
                            _ => body.text.chars().take(140).collect::<String>(),
                        };
                        let payload = serde_json::json!({
                            "channel_id": format!("dm-{}",peer.encode()),
                            "direct_peer": peer.encode(), "message_id": format!("dm-{id}"),
                            "parent_message_id": parent, "author_id": d.sender.encode(),
                            "snippet": snippet, "timestamp_ms": body.timestamp,
                            "previous": d.receipt.previous, "row": row,
                        });
                        let (kind, space) = if alert { ("chat_message", me) } else { ("direct_changed", peer) };
                        engine_rx.notify_ui_payload(kind, &space.encode(), Some(payload.to_string()));
                    }
                    RealtimeServerFrame::NewInboxMessage { .. } => {
                        let _ = engine_rx.pull_inbox().await;
                        engine_rx.notify_ui("inbox", &engine_rx.user_id().encode());
                    }
                    RealtimeServerFrame::EphemeralBroadcast {
                        team_head, sender_hash,
                        team_id,
                        room_hash,
                        epoch,
                        sender_user_id,
                        sender_device_id,
                        envelope,
                        signature,
                    } => {
                        let room_name =
                            rooms_rx.lock().unwrap().get(&(team_id, room_hash)).cloned();
                        let Some(room_name) = room_name else { continue };

                        if engine_rx
                            .accept_ephemeral_at(&team_head, &sender_hash,
                                team_id,
                                epoch,
                                sender_user_id,
                                sender_device_id,
                                &envelope,
                                &signature,
                            )
                            .await
                            .is_err()
                        {
                            continue;
                        }
                        let Ok(ptk) = engine_rx
                            .get_space_key_for_epoch(SpaceId::Team(team_id), epoch)
                            .await
                        else {
                            continue;
                        };
                        let room_key = ptk.derive_subkey_with_salt(
                            "encollab-v1-ephemeral-room",
                            room_name.as_bytes(),
                        );
                        let aad = format!("eph:{}:{}:{}", team_id, room_hash, epoch);
                        if let Ok(pt) = aead_decrypt(&room_key, aad.as_bytes(), &envelope) {
                            if let Ok(body) = String::from_utf8(pt) {
                                if let Some(sig_json) = body.strip_prefix("::webrtc::") {
                                    // Ephemeral WebRTC SDP/ICE signaling — RAM-only relay to browser
                                    let wrapped = serde_json::json!({
                                        "room": room_name,
                                        "from": sender_user_id.encode(),
                                        "signal": serde_json::from_str::<serde_json::Value>(sig_json).unwrap_or(serde_json::Value::Null),
                                    });
                                    engine_rx.notify_ui_payload(
                                        "webrtc_signal",
                                        &team_id.encode(),
                                        Some(wrapped.to_string()),
                                    );
                                } else if let Some(cursor_json) = body.strip_prefix("::cursor::") {
                                    // Live-doc cursor presence stays in RAM and is never stored as chat.
                                    if room_name.starts_with("doc-presence:") {
                                        if let Ok(cursor) = serde_json::from_str::<serde_json::Value>(cursor_json) {
                                            let wrapped = serde_json::json!({
                                                "room": room_name,
                                                "from": sender_user_id.encode(),
                                                "cursor": cursor,
                                            });
                                            engine_rx.notify_ui_payload(
                                                "doc_presence",
                                                &team_id.encode(),
                                                Some(wrapped.to_string()),
                                            );
                                        }
                                    }
                                } else {
                                    let ts_ms = chrono::Utc::now().timestamp_millis();
                                    engine_rx.record_ephemeral_in_ram(EphemeralMessageView {
                                        team_id: team_id.encode(), room_name,
                                        sender_user_id: sender_user_id.encode(), body, timestamp_ms:ts_ms,
                                    });
                                }
                            }
                        }
                    }
                    RealtimeServerFrame::EphemeralPresence { .. } | RealtimeServerFrame::Pong => {}
                }
            }

        });

        Ok(Self {
            tx,
            joined_rooms,
            revoked_teams,
            task: Arc::new(Mutex::new(Some(join_handle))),
        })
    }

    pub fn subscribe_space(&self, space_id: SpaceId) {
        let _ = self
            .tx
            .send(RealtimeClientFrame::SubscribeSpace { space_id });
    }

    /// Subscribe to a team and join every known ephemeral chat room so live
    /// messages and notifications arrive without opening that channel first.
    pub async fn watch_team(&self, engine: &ClientEngine, team_id: TeamId) {
        self.subscribe_space(SpaceId::Team(team_id));
        join_team_channels_now(&self.tx, &self.joined_rooms, engine, team_id).await;
    }

    pub async fn join_ephemeral_room(
        &self,
        engine: &ClientEngine,
        team_id: TeamId,
        room_name: &str,
    ) -> anyhow::Result<Hash32> {
        join_one_channel(&self.tx, &self.joined_rooms, engine, team_id, room_name).await
    }

    pub async fn leave_ephemeral_room(
        &self,
        engine: &ClientEngine,
        team_id: TeamId,
        room_name: &str,
    ) -> anyhow::Result<()> {
        let (_epoch, ptk) = engine.get_space_current_key(SpaceId::Team(team_id)).await?;
        let room_key = ptk.derive_subkey_with_salt("encollab-v1-ephemeral-room", room_name.as_bytes());
        let room_hash = Hash32::hash_domain("encollab-v1-room-hash", room_key.as_bytes());
        if self.joined_rooms.lock().unwrap().remove(&(team_id, room_hash)).is_some() {
            let _ = self.tx.send(RealtimeClientFrame::LeaveEphemeralRoom { team_id, room_hash });
        }
        Ok(())
    }

    pub async fn send_ephemeral_message(
        &self,
        engine: &ClientEngine,
        team_id: TeamId,
        room_name: &str,
        body: &str,
    ) -> anyhow::Result<()> {
        let (epoch, ptk) = engine.get_space_current_key(SpaceId::Team(team_id)).await?;
        let (room_hash, envelope, signature) =
            engine.encrypt_ephemeral_frame(team_id, room_name, epoch, &ptk, body)?;
        self.joined_rooms
            .lock()
            .unwrap()
            .insert((team_id, room_hash), room_name.to_string());
        let _ = self.tx.send(RealtimeClientFrame::EphemeralMessage {
            team_id,
            room_hash,
            epoch,
            sender_user_id: engine.user_id(),
            sender_device_id: engine.device_id(),
            envelope,
            signature,
        });
        Ok(())
    }

    pub fn was_team_revoked(&self, team_id: &TeamId) -> bool {
        self.revoked_teams.lock().unwrap().contains(team_id)
    }

    pub(crate) fn connected(&self) -> bool {
        !self.tx.is_closed() && self.task.lock().unwrap().as_ref().is_some_and(|h| !h.is_finished())
    }

    pub fn close(&self) {
        if let Some(h) = self.task.lock().unwrap().take() {
            h.abort();
        }
    }
}

async fn join_team_channels_now(
    tx: &mpsc::UnboundedSender<RealtimeClientFrame>,
    joined_rooms: &Arc<Mutex<HashMap<(TeamId, Hash32), String>>>,
    engine: &ClientEngine,
    team_id: TeamId,
) {
    let mut rooms: Vec<String> = engine
        .db
        .list_channels(&SpaceId::Team(team_id))
        .unwrap_or_default()
        .into_iter()
        .map(|c| c.channel_id)
        .collect();
    if !rooms.iter().any(|r| r == "general") {
        rooms.push("general".into());
    }
    for room in rooms {
        let _ = join_one_channel(tx, joined_rooms, engine, team_id, &room).await;
    }
}

async fn join_one_channel(
    tx: &mpsc::UnboundedSender<RealtimeClientFrame>,
    joined_rooms: &Arc<Mutex<HashMap<(TeamId, Hash32), String>>>,
    engine: &ClientEngine,
    team_id: TeamId,
    room_name: &str,
) -> anyhow::Result<Hash32> {
    let (_epoch, ptk) = engine.get_space_current_key(SpaceId::Team(team_id)).await?;
    let room_key = ptk.derive_subkey_with_salt("encollab-v1-ephemeral-room", room_name.as_bytes());
    let room_hash = Hash32::hash_domain("encollab-v1-room-hash", room_key.as_bytes());
    if joined_rooms.lock().unwrap().insert((team_id, room_hash), room_name.to_string()).is_some() {
        return Ok(room_hash);
    }
    let _ = tx.send(RealtimeClientFrame::JoinEphemeralRoom { team_id, room_hash });
    Ok(room_hash)
}
