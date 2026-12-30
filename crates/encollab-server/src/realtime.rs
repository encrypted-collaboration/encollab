use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use axum::body::Bytes;
use tokio::sync::{Notify, OwnedSemaphorePermit, Semaphore};

use tokio::sync::mpsc;

use encollab_crypto::{DeviceId, Hash32, TeamId, UserId};
use encollab_proto::{RealtimeServerFrame, SpaceId};

type ConnId = u64;

// A slow consumer must reconnect and recover at a signed checkpoint,
// never continue past a silently dropped durable frame.
type Packet = (Bytes, OwnedSemaphorePermit);
struct Outbox {
    tx: mpsc::Sender<Packet>,
    budget: Arc<Semaphore>,
    overflow: Arc<Notify>,
}

impl Outbox {
    fn send(&self, frame: RealtimeServerFrame) {
        self.enqueue(encollab_crypto::to_cbor(&frame).ok().map(Bytes::from));
    }

    fn enqueue(&self, data: Option<Bytes>) {
        if let Some(bytes) = data {
            if let Ok(n) = u32::try_from(bytes.len()) {
                if let Ok(permit) = self.budget.clone().try_acquire_many_owned(n) {
                    if self.tx.try_send((bytes,permit)).is_ok() { return; }
                }
            }
        }
        self.overflow.notify_one();
    }
}

struct ActiveConn {
    user_id: UserId,
    #[allow(dead_code)]
    device_id: DeviceId,
    tx: Outbox,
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
    ) -> (ConnId, mpsc::Receiver<Packet>, Arc<Notify>) {
        let (tx, rx) = mpsc::channel(256);
        let overflow = Arc::new(Notify::new());
        let tx = Outbox { tx, budget: Arc::new(Semaphore::new(32*1024*1024)), overflow: overflow.clone() };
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
        (id, rx, overflow)
    }

    pub fn unregister(&self, conn_id: ConnId) {
        let mut inner = self.inner.lock().unwrap();
        inner.conns.remove(&conn_id);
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
            c.ephemeral_rooms.insert((team_id, room_hash));
        }
    }

    pub fn leave_ephemeral(&self, conn_id: ConnId, team_id: TeamId, room_hash: Hash32) {
        let mut inner = self.inner.lock().unwrap();
        if let Some(c) = inner.conns.get_mut(&conn_id) {
            c.ephemeral_rooms.remove(&(team_id, room_hash));
        }
    }

    pub fn send_checkpoint(&self, id: ConnId, frame: RealtimeServerFrame) {
        if let Some(c) = self.inner.lock().unwrap().conns.get(&id) {
            c.tx.send(frame);
        }
    }

    pub fn broadcast_space(&self, space: SpaceId, frame: RealtimeServerFrame) {
        let data = encollab_crypto::to_cbor(&frame).ok().map(Bytes::from);
        for c in self.inner.lock().unwrap().conns.values() {
            if c.spaces.contains(&space) {
                c.tx.enqueue(data.clone());
            }
        }
    }

    pub fn broadcast_ephemeral(
        &self,
        team_id: TeamId,
        room_hash: Hash32,
        frame: RealtimeServerFrame,
    ) {
        let data = encollab_crypto::to_cbor(&frame).ok().map(Bytes::from);
        let inner = self.inner.lock().unwrap();
        for c in inner.conns.values() {
            if c.ephemeral_rooms.contains(&(team_id, room_hash)) {
                c.tx.enqueue(data.clone());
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
            c.tx.send(RealtimeServerFrame::DirectDelivery { delivery: Box::new(delivery) });
        }
    }

    pub fn notify_inbox(&self, recipient: &UserId, msg_id: u64) {
        let inner = self.inner.lock().unwrap();
        for c in inner.conns.values() {
            if &c.user_id == recipient {
                c.tx.send(RealtimeServerFrame::NewInboxMessage { msg_id });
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
                }
                if was_sub || !rooms.is_empty() {
                    c.tx.send(RealtimeServerFrame::TeamAccessRevoked { team_id });
                }
            } else if c.spaces.contains(&space) || added_set.contains(&c.user_id) {
                c.tx.send(RealtimeServerFrame::TeamMembershipChanged {
                    team_id,
                    new_sigchain_seq: new_seq,
                });
            }
        }
    }
}

#[tokio::test]
async fn slow_consumer_signals_disconnect_and_releases_budget() {
    let (tx, mut rx) = mpsc::channel(1);
    let q = Outbox { tx, budget: Arc::new(Semaphore::new(4)), overflow: Arc::new(Notify::new()) };
    q.enqueue(Some(Bytes::from_static(b"test")));
    q.enqueue(Some(Bytes::from_static(b"x")));
    tokio::time::timeout(std::time::Duration::from_secs(1), q.overflow.notified()).await.unwrap();
    drop(rx.try_recv().unwrap());
    assert_eq!(q.budget.available_permits(), 4);
}
