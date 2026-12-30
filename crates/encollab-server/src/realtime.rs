use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

use tokio::sync::mpsc;

use encollab_crypto::{DeviceId, Hash32, TeamId, UserId};
use encollab_proto::{RealtimeServerFrame, SpaceId};

type ConnId = u64;

struct ActiveConn {
    user_id: UserId,
    #[allow(dead_code)]
    device_id: DeviceId,
    tx: mpsc::UnboundedSender<RealtimeServerFrame>,
    spaces: HashSet<SpaceId>,
    ephemeral_rooms: HashSet<(TeamId, Hash32)>,
}

/// Pure in-memory realtime fanout orchestrator for persistent event push and
/// NEVER-STORED ephemeral chat rooms.
#[derive(Default)]
pub struct RealtimeHub {
    inner: Mutex<HubInner>,
    // Preserve commit order through fanout, including revocation and subscribe.
    // Fixed stripes bound memory independently of the number of subscriptions.
    order: [tokio::sync::Mutex<()>; 32],
}

#[derive(Default)]
struct HubInner {
    next_id: ConnId,
    conns: HashMap<ConnId, ActiveConn>,
}

impl RealtimeHub {
    pub fn new() -> Self {
        Self::default()
    }

    pub async fn order_space(&self, space: SpaceId) -> tokio::sync::MutexGuard<'_, ()> {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        space.hash(&mut h);
        self.order[h.finish() as usize % self.order.len()].lock().await
    }

    pub fn register(
        &self,
        user_id: UserId,
        device_id: DeviceId,
    ) -> (ConnId, mpsc::UnboundedReceiver<RealtimeServerFrame>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let mut inner = self.inner.lock().unwrap();
        inner.next_id += 1;
        let id = inner.next_id;
        inner.conns.insert(
            id,
            ActiveConn {
                user_id,
                device_id,
                tx,
                spaces: HashSet::new(),
                ephemeral_rooms: HashSet::new(),
            },
        );
        (id, rx)
    }

    pub fn unregister(&self, conn_id: ConnId) {
        let mut inner = self.inner.lock().unwrap();
        if let Some(removed) = inner.conns.remove(&conn_id) {
            for (tid, room) in removed.ephemeral_rooms {
                broadcast_presence_locked(&inner, tid, room);
            }
        }
    }

    pub fn subscribe_space(&self, conn_id: ConnId, space_id: SpaceId) {
        let mut inner = self.inner.lock().unwrap();
        if let Some(c) = inner.conns.get_mut(&conn_id) {
            c.spaces.insert(space_id);
        }
    }

    pub fn unsubscribe_space(&self, conn_id: ConnId, space_id: SpaceId) {
        let mut inner = self.inner.lock().unwrap();
        if let Some(c) = inner.conns.get_mut(&conn_id) {
            c.spaces.remove(&space_id);
        }
    }

    pub fn join_ephemeral(&self, conn_id: ConnId, team_id: TeamId, room_hash: Hash32) {
        let mut inner = self.inner.lock().unwrap();
        if let Some(c) = inner.conns.get_mut(&conn_id) {
            if !c.ephemeral_rooms.insert((team_id, room_hash)) { return; }
        }
        broadcast_presence_locked(&inner, team_id, room_hash);
    }

    pub fn leave_ephemeral(&self, conn_id: ConnId, team_id: TeamId, room_hash: Hash32) {
        let mut inner = self.inner.lock().unwrap();
        if let Some(c) = inner.conns.get_mut(&conn_id) {
            c.ephemeral_rooms.remove(&(team_id, room_hash));
        }
        broadcast_presence_locked(&inner, team_id, room_hash);
    }

    pub fn send_checkpoint(&self, id: ConnId, frame: RealtimeServerFrame) {
        if let Some(c) = self.inner.lock().unwrap().conns.get(&id) {
            let _ = c.tx.send(frame);
        }
    }

    pub fn broadcast_space(&self, space: SpaceId, frame: RealtimeServerFrame) {
        for c in self.inner.lock().unwrap().conns.values() {
            if c.spaces.contains(&space) {
                let _ = c.tx.send(frame.clone());
            }
        }
    }

    pub fn broadcast_ephemeral(
        &self,
        team_id: TeamId,
        room_hash: Hash32,
        frame: RealtimeServerFrame,
    ) {
        let inner = self.inner.lock().unwrap();
        for c in inner.conns.values() {
            if c.ephemeral_rooms.contains(&(team_id, room_hash)) {
                let _ = c.tx.send(frame.clone());
            }
        }
    }

    pub fn notify_direct(&self, msg: &encollab_proto::DirectRecord, sender_head: Hash32,
                         receipt: encollab_proto::DirectReceipt) {
        let inner = self.inner.lock().unwrap();
        for c in inner.conns.values() {
            let sealed = if c.user_id == msg.recipient {
                &msg.incoming
            } else if c.user_id == msg.sender && !msg.profile {
                &msg.outgoing
            } else { continue };
            let delivery = encollab_proto::DirectDelivery {
                receipt, sender_head, sender: msg.sender, device: msg.device,
                recipient: msg.recipient, profile: msg.profile, sealed: sealed.clone(),
            };
            let _ = c.tx.send(RealtimeServerFrame::DirectDelivery { delivery: Box::new(delivery) });
        }
    }

    pub fn notify_inbox(&self, recipient: &UserId, msg_id: u64) {
        let inner = self.inner.lock().unwrap();
        for c in inner.conns.values() {
            if &c.user_id == recipient {
                let _ = c.tx.send(RealtimeServerFrame::NewInboxMessage { msg_id });
            }
        }
    }

    /// Immediately evict removed members from team subscriptions & ephemeral rooms,
    /// and notify remaining members of the SigChain update.
    pub fn notify_team_sigchain_update(
        &self,
        team_id: TeamId,
        new_seq: u64,
        removed_users: &[UserId],
    ) {
        self.notify_team_sigchain_update_with_added(team_id, new_seq, removed_users, &[]);
    }

    pub fn notify_team_sigchain_update_with_added(
        &self,
        team_id: TeamId,
        new_seq: u64,
        removed_users: &[UserId],
        added_users: &[UserId],
    ) {
        let mut inner = self.inner.lock().unwrap();
        let space = SpaceId::Team(team_id);
        let removed_set: HashSet<UserId> = removed_users.iter().copied().collect();
        let added_set: HashSet<UserId> = added_users.iter().copied().collect();
        let mut affected_rooms = HashSet::new();

        for c in inner.conns.values_mut() {
            if removed_set.contains(&c.user_id) {
                let was_sub = c.spaces.remove(&space);
                let rooms: Vec<Hash32> = c
                    .ephemeral_rooms
                    .iter()
                    .filter(|(t, _)| *t == team_id)
                    .map(|(_, r)| *r)
                    .collect();
                for r in &rooms {
                    c.ephemeral_rooms.remove(&(team_id, *r));
                    affected_rooms.insert(*r);
                }
                if was_sub || !rooms.is_empty() {
                    let _ =
                        c.tx.send(RealtimeServerFrame::TeamAccessRevoked { team_id });
                }
            } else if c.spaces.contains(&space) || added_set.contains(&c.user_id) {
                let _ = c.tx.send(RealtimeServerFrame::TeamMembershipChanged {
                    team_id,
                    new_sigchain_seq: new_seq,
                });
            }
        }

        for r in affected_rooms {
            broadcast_presence_locked(&inner, team_id, r);
        }
    }
}

fn broadcast_presence_locked(inner: &HubInner, team_id: TeamId, room_hash: Hash32) {
    let mut users: Vec<UserId> = inner
        .conns
        .values()
        .filter(|c| c.ephemeral_rooms.contains(&(team_id, room_hash)))
        .map(|c| c.user_id)
        .collect();
    users.sort();
    users.dedup();

    let frame = RealtimeServerFrame::EphemeralPresence {
        team_id,
        room_hash,
        active_users: users,
    };
    for c in inner.conns.values() {
        if c.ephemeral_rooms.contains(&(team_id, room_hash)) {
            let _ = c.tx.send(frame.clone());
        }
    }
}
