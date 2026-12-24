//! Where a role or a role assignment came from (ADR 0005 §2).

/// Origin of a role or of a token-role assignment. Stored as `t1scout`, `client` or `migration`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Origin {
    /// Created in t1scout.
    T1scout,
    /// Created by a client through the v2 API.
    Client,
    /// Created during migration. Assignment UI copy later: "added during migration".
    Migration,
}

impl Origin {
    /// Every origin, in storage-token order.
    pub const ALL: [Self; 3] = [Self::T1scout, Self::Client, Self::Migration];

    /// Stable storage form.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::T1scout => "t1scout",
            Self::Client => "client",
            Self::Migration => "migration",
        }
    }

    /// Exact match on [`Self::as_str`]. Unknown text is `None`.
    pub fn from_stored(s: &str) -> Option<Self> {
        match s {
            "t1scout" => Some(Self::T1scout),
            "client" => Some(Self::Client),
            "migration" => Some(Self::Migration),
            _ => None,
        }
    }
}
