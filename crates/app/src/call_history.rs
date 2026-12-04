use std::{net::SocketAddr, time::SystemTime};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CallOutcome {
    Answered,
    Rejected,
    Cancelled,
    Failed,
}

#[derive(Debug)]
pub(super) struct CallEntry {
    pub peer: SocketAddr,
    pub name: Option<String>,
    pub outcome: CallOutcome,
    pub at: SystemTime,
}

#[derive(Debug)]
struct CallPeer {
    address: SocketAddr,
    name: Option<String>,
}

#[derive(Debug, Default)]
pub(super) struct CallHistory {
    pending: Option<CallPeer>,
    active: Option<CallPeer>,
    entries: Vec<CallEntry>,
}

impl CallHistory {
    pub fn entries(&self) -> &[CallEntry] {
        &self.entries
    }
    pub fn incoming(&mut self, peer: SocketAddr) {
        self.incoming_named(peer, None);
    }
    pub fn incoming_named(&mut self, peer: SocketAddr, name: Option<String>) {
        self.pending = Some(self.peer_from_pending(peer, name));
    }
    #[cfg(test)]
    pub fn connected(&mut self, peer: SocketAddr) {
        self.connected_named(peer, None);
    }
    pub fn connected_named(&mut self, peer: SocketAddr, name: Option<String>) {
        self.active = Some(self.peer_from_pending(peer, name));
    }
    pub fn active_name(&self) -> Option<&str> {
        self.active.as_ref().and_then(|peer| peer.name.as_deref())
    }
    pub fn cancelled(&mut self, peer: SocketAddr) {
        self.record_pending(peer, CallOutcome::Cancelled);
    }
    pub fn rejected(&mut self, peer: SocketAddr) {
        self.record_pending(peer, CallOutcome::Rejected);
    }
    pub fn failed(&mut self) {
        if let Some(peer) = self.active.take().or_else(|| self.pending.take()) {
            self.pending = None;
            self.record(peer, CallOutcome::Failed);
        }
    }
    pub fn finished(&mut self, outcome: CallOutcome) {
        if let Some(peer) = self.active.take() {
            self.record(peer, outcome);
        }
    }
    fn peer_from_pending(&mut self, address: SocketAddr, name: Option<String>) -> CallPeer {
        let pending = self.pending.take();
        let name = name.or_else(|| {
            pending
                .filter(|peer| peer.address == address)
                .and_then(|peer| peer.name)
        });
        CallPeer { address, name }
    }
    fn record_pending(&mut self, address: SocketAddr, outcome: CallOutcome) {
        if let Some(peer) = self.pending.take_if(|peer| peer.address == address) {
            self.record(peer, outcome);
        }
    }
    fn record(&mut self, peer: CallPeer, outcome: CallOutcome) {
        self.entries.insert(
            0,
            CallEntry {
                peer: peer.address,
                name: peer.name,
                outcome,
                at: SystemTime::now(),
            },
        );
        self.entries.truncate(100);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::SocketAddr;

    #[test]
    fn pending_call_is_not_reported_as_answered_and_cancel_is_recorded_once() {
        let peer: SocketAddr = "192.168.1.8:47823".parse().unwrap();
        let mut history = CallHistory::default();
        history.incoming_named(peer, Some("Estúdio".into()));
        history.incoming(peer);
        assert!(history.entries().is_empty());
        history.cancelled(peer);
        history.cancelled(peer);
        assert_eq!(history.entries().len(), 1);
        assert_eq!(history.entries()[0].outcome, CallOutcome::Cancelled);
        assert_eq!(history.entries()[0].name.as_deref(), Some("Estúdio"));
    }

    #[test]
    fn failed_pending_call_does_not_remain_pending() {
        let peer: SocketAddr = "192.168.1.8:47823".parse().unwrap();
        let mut history = CallHistory::default();
        history.incoming_named(peer, Some("Estúdio".into()));
        history.failed();
        history.failed();
        assert_eq!(history.entries().len(), 1);
        assert_eq!(history.entries()[0].outcome, CallOutcome::Failed);
        assert_eq!(history.entries()[0].name.as_deref(), Some("Estúdio"));
    }

    #[test]
    fn duplicate_rejection_is_ignored() {
        let peer: SocketAddr = "192.168.1.8:47823".parse().unwrap();
        let mut history = CallHistory::default();
        history.incoming_named(peer, Some("Estúdio".into()));
        history.rejected(peer);
        history.rejected(peer);
        assert_eq!(history.entries().len(), 1);
        assert_eq!(history.entries()[0].outcome, CallOutcome::Rejected);
        assert_eq!(history.entries()[0].name.as_deref(), Some("Estúdio"));
    }

    #[test]
    fn accepted_call_is_recorded_only_when_connected_and_finished() {
        let peer: SocketAddr = "192.168.1.8:47823".parse().unwrap();
        let mut history = CallHistory::default();
        history.incoming_named(peer, Some("Estúdio".into()));
        history.connected(peer);
        assert!(history.entries().is_empty());
        history.finished(CallOutcome::Answered);
        history.finished(CallOutcome::Answered);
        assert_eq!(history.entries().len(), 1);
        assert_eq!(history.entries()[0].outcome, CallOutcome::Answered);
        assert_eq!(history.entries()[0].name.as_deref(), Some("Estúdio"));
    }

    #[test]
    fn failed_connected_call_records_its_name_and_address() {
        let peer: SocketAddr = "192.168.1.8:47823".parse().unwrap();
        let mut history = CallHistory::default();
        history.connected_named(peer, Some("Estúdio".into()));
        history.failed();

        let entry = &history.entries()[0];
        assert_eq!(entry.outcome, CallOutcome::Failed);
        assert_eq!(entry.peer, peer);
        assert_eq!(entry.name.as_deref(), Some("Estúdio"));
    }

    #[test]
    fn unknown_connected_peer_does_not_inherit_another_peers_name() {
        let first: SocketAddr = "192.168.1.8:47823".parse().unwrap();
        let second: SocketAddr = "192.168.1.9:47823".parse().unwrap();
        let mut history = CallHistory::default();
        history.incoming_named(first, Some("Estúdio".into()));
        history.connected(second);
        history.finished(CallOutcome::Answered);

        let entry = &history.entries()[0];
        assert_eq!(entry.peer, second);
        assert_eq!(entry.name, None);
    }
}
