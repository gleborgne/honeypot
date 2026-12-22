//! Build/test guard-rail (spec §8, "current branch" mode): one `run_check` at a
//! time per repository, granted in FIFO order.

use std::collections::{BTreeMap, HashMap, VecDeque};

/// One request for a repository's check lock.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CheckTicket(u64);

/// Pure keyed FIFO lock table. `K` identifies a repository (e.g. its path).
///
/// The head of each queue holds the lock; the others wait in arrival order.
#[derive(Debug)]
pub struct CheckLockTable<K> {
    queues: BTreeMap<K, VecDeque<CheckTicket>>,
    keys: HashMap<CheckTicket, K>,
    next: u64,
}

impl<K> Default for CheckLockTable<K> {
    fn default() -> Self {
        Self {
            queues: BTreeMap::new(),
            keys: HashMap::new(),
            next: 0,
        }
    }
}

impl<K: Ord + Clone> CheckLockTable<K> {
    pub fn new() -> Self {
        Self::default()
    }

    /// Queues a request. Returns the ticket and whether it holds the lock now.
    pub fn acquire(&mut self, key: K) -> (CheckTicket, bool) {
        let ticket = CheckTicket(self.next);
        self.next += 1;
        let queue = self.queues.entry(key.clone()).or_default();
        queue.push_back(ticket);
        let granted = queue.len() == 1;
        self.keys.insert(ticket, key);
        (ticket, granted)
    }

    /// Releases a held lock, or cancels a waiting request. Returns the ticket
    /// that now holds the lock, if the release handed it over.
    pub fn release(&mut self, ticket: CheckTicket) -> Option<CheckTicket> {
        let key = self.keys.remove(&ticket)?;
        let queue = self.queues.get_mut(&key)?;
        let was_holder = queue.front() == Some(&ticket);
        queue.retain(|t| *t != ticket);
        let next = if was_holder {
            queue.front().copied()
        } else {
            None
        };
        if queue.is_empty() {
            self.queues.remove(&key);
        }
        next
    }

    pub fn holder(&self, key: &K) -> Option<CheckTicket> {
        self.queues.get(key).and_then(|q| q.front().copied())
    }

    /// Waiting tickets (holder excluded), oldest first.
    pub fn waiting(&self, key: &K) -> Vec<CheckTicket> {
        self.queues
            .get(key)
            .map(|q| q.iter().skip(1).copied().collect())
            .unwrap_or_default()
    }

    pub fn is_held(&self, ticket: CheckTicket) -> bool {
        self.keys
            .get(&ticket)
            .is_some_and(|key| self.holder(key) == Some(ticket))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_holder_per_repository_in_fifo_order() {
        let mut table = CheckLockTable::new();
        let (a, a_now) = table.acquire("repo1");
        let (b, b_now) = table.acquire("repo1");
        let (c, c_now) = table.acquire("repo1");
        let (other, other_now) = table.acquire("repo2");
        assert!(a_now && !b_now && !c_now && other_now);
        assert_eq!(table.waiting(&"repo1"), vec![b, c]);

        assert_eq!(table.release(a), Some(b));
        assert!(table.is_held(b) && !table.is_held(c));
        assert_eq!(table.release(b), Some(c));
        assert_eq!(table.release(c), None);
        assert_eq!(table.holder(&"repo1"), None);
        assert_eq!(table.holder(&"repo2"), Some(other));
    }

    #[test]
    fn cancelling_a_waiter_keeps_the_order() {
        let mut table = CheckLockTable::new();
        let (a, _) = table.acquire("repo");
        let (b, _) = table.acquire("repo");
        let (c, _) = table.acquire("repo");
        assert_eq!(
            table.release(b),
            None,
            "cancelling a waiter hands nothing over"
        );
        assert_eq!(table.release(a), Some(c));
        assert_eq!(table.release(a), None, "double release is harmless");
    }
}
