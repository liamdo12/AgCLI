use serde::{Deserialize, Serialize};

/// Stable identifier of a tab, unique within a session file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TabId(pub u64);

/// Stable identifier of a group, unique within a session file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct GroupId(pub u64);

/// Hands out ids that are unique across every window of a session file.
#[derive(Clone, Debug, Default)]
pub struct IdGen {
    next: u64,
}

impl IdGen {
    /// Starts after the largest id already in use.
    pub fn after(max_used: u64) -> Self {
        Self { next: max_used + 1 }
    }

    pub fn tab(&mut self) -> TabId {
        TabId(self.bump())
    }

    pub fn group(&mut self) -> GroupId {
        GroupId(self.bump())
    }

    fn bump(&mut self) -> u64 {
        self.next = self.next.max(1);
        let id = self.next;
        self.next += 1;
        id
    }
}
