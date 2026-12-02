//! Which asynchronous replies still matter.
//!
//! IMAP replies come back on a channel, long after the selection that asked for
//! them may have moved on. [`Latest`] tags list fetches so a late page for a
//! folder the user already left is dropped. [`BodyLoads`] does the same for
//! message bodies and also keeps at most one fetch in flight: arrowing down the
//! list asks for a body per row, and queueing all of them behind a slow server
//! would show every stale message in turn before the one the user stopped on.

/// A counter of requests where only the newest reply is wanted.
#[derive(Debug, Default)]
pub struct Latest {
    current: u64,
}

impl Latest {
    /// Starts a request, superseding every earlier one, and returns its id.
    pub fn begin(&mut self) -> u64 {
        self.current += 1;
        self.current
    }

    /// Whether `id` is still the newest request.
    pub fn is_current(&self, id: u64) -> bool {
        id == self.current
    }
}

/// What to do with a body reply, and what to fetch next.
#[derive(Debug, PartialEq, Eq)]
pub struct Finished<K> {
    /// The message the reply is for, when it is the one the user is looking
    /// at: show it.
    pub show: Option<K>,
    /// The message to fetch now that the connection is free, with its request id.
    pub next: Option<(K, u64)>,
}

/// Body fetches for a selection that changes faster than the server answers.
#[derive(Debug)]
pub struct BodyLoads<K> {
    ids: Latest,
    in_flight: Option<(K, u64)>,
    wanted: Option<K>,
}

impl<K> Default for BodyLoads<K> {
    fn default() -> Self {
        Self { ids: Latest::default(), in_flight: None, wanted: None }
    }
}

impl<K: Clone + PartialEq> BodyLoads<K> {
    /// The user selected `key`. Returns the request to send now, or `None` when
    /// it has to wait for the fetch already in flight (or is that fetch).
    pub fn want(&mut self, key: K) -> Option<(K, u64)> {
        if self.wanted.as_ref() == Some(&key) {
            return None;
        }
        self.wanted = Some(key);
        self.start_wanted()
    }

    /// The user selected nothing (or left the folder): whatever is in flight is
    /// no longer wanted.
    pub fn cancel(&mut self) {
        self.wanted = None;
    }

    /// Forgets the fetch in flight and the selection: the request could not
    /// be sent, or the connection that would answer it is gone. Ids keep
    /// counting, so a late reply to the old request is still ignored.
    pub fn reset(&mut self) {
        self.in_flight = None;
        self.wanted = None;
    }

    /// A reply (body or failure) for request `id` arrived. Matched by id
    /// alone: the caller's idea of where the message lives may have moved on
    /// (another folder opened), and the fetch must end all the same.
    pub fn finished(&mut self, id: u64) -> Finished<K> {
        let Some((key, _)) = self.in_flight.take_if(|(_, i)| *i == id) else {
            return Finished { show: None, next: None };
        };
        if self.wanted.as_ref() == Some(&key) {
            return Finished { show: Some(key), next: None };
        }
        Finished { show: None, next: self.start_wanted() }
    }

    fn start_wanted(&mut self) -> Option<(K, u64)> {
        if self.in_flight.is_some() {
            return None;
        }
        let key = self.wanted.clone()?;
        let id = self.ids.begin();
        self.in_flight = Some((key.clone(), id));
        Some((key, id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_newest_list_request_is_current() {
        let mut latest = Latest::default();
        let first = latest.begin();
        let second = latest.begin();
        assert!(!latest.is_current(first));
        assert!(latest.is_current(second));
    }

    #[test]
    fn the_first_selection_is_fetched_immediately() {
        let mut loads = BodyLoads::default();
        assert_eq!(loads.want(7u32), Some((7, 1)));
    }

    #[test]
    fn selections_made_while_a_fetch_is_in_flight_collapse_to_the_last_one() {
        let mut loads = BodyLoads::default();
        let (_, first) = loads.want(1u32).unwrap();
        assert_eq!(loads.want(2), None);
        assert_eq!(loads.want(3), None);

        let done = loads.finished(first);
        assert_eq!(done.show, None, "message 1 is no longer selected");
        let (key, id) = done.next.expect("the latest selection is fetched next");
        assert_eq!(key, 3);
        assert_eq!(loads.finished(id).show, Some(3));
    }

    #[test]
    fn a_reply_for_the_selected_message_is_shown_and_starts_nothing() {
        let mut loads = BodyLoads::default();
        let (_, id) = loads.want(1u32).unwrap();
        assert_eq!(loads.finished(id), Finished { show: Some(1), next: None });
    }

    #[test]
    fn a_reply_that_matches_no_request_is_ignored() {
        let mut loads = BodyLoads::default();
        let (_, id) = loads.want(1u32).unwrap();
        assert_eq!(loads.finished(id + 1), Finished { show: None, next: None });
        assert_eq!(loads.finished(id), Finished { show: Some(1), next: None });
    }

    #[test]
    fn cancelling_drops_the_reply_and_fetches_nothing_more() {
        let mut loads = BodyLoads::default();
        let (_, id) = loads.want(1u32).unwrap();
        loads.cancel();
        assert_eq!(loads.finished(id), Finished { show: None, next: None });
        assert_eq!(loads.want(1), Some((1, 2)), "selecting it again fetches it again");
    }

    #[test]
    fn a_fetch_ends_even_when_its_folder_was_left() {
        let mut loads = BodyLoads::default();
        let (_, id) = loads.want((0u32, "INBOX")).unwrap();
        loads.cancel();
        assert_eq!(loads.want((0, "Sent")), None, "waits for the INBOX fetch");
        let next = loads.finished(id).next;
        assert_eq!(next.map(|(key, _)| key), Some((0, "Sent")));
    }

    #[test]
    fn after_a_reset_the_next_selection_is_fetched_and_old_replies_ignored() {
        let mut loads = BodyLoads::default();
        let (_, old) = loads.want(1u32).unwrap();
        loads.reset();
        let (_, id) = loads.want(1).expect("fetched again");
        assert_ne!(id, old);
        assert_eq!(loads.finished(old), Finished { show: None, next: None });
        assert_eq!(loads.finished(id).show, Some(1));
    }

    #[test]
    fn reselecting_the_message_being_fetched_does_not_refetch() {
        let mut loads = BodyLoads::default();
        loads.want(1u32).unwrap();
        assert_eq!(loads.want(1), None);
    }
}
