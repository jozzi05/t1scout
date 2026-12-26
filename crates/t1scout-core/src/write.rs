//! Shared uniqueness, first-seen and stamp-count helpers for core storage services.

use std::collections::HashSet;
use std::hash::Hash;
use std::num::NonZeroU32;

/// True when every item is distinct. An empty iterator is unique.
pub(crate) fn all_unique<T: Eq + Hash>(items: impl IntoIterator<Item = T>) -> bool {
    let mut seen = HashSet::new();
    items.into_iter().all(|item| seen.insert(item))
}

/// First occurrence of each item, in input order.
pub(crate) fn first_seen<T: Eq + Hash + Copy>(items: &[T]) -> Vec<T> {
    let mut seen = HashSet::new();
    items
        .iter()
        .copied()
        .filter(|item| seen.insert(*item))
        .collect()
}

/// Stamp count for [`crate::clock::tick`]. `None` when `len` is 0 or does not fit in `u32`.
pub(crate) fn tick_count(len: usize) -> Option<NonZeroU32> {
    u32::try_from(len).ok().and_then(NonZeroU32::new)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::id::CoreId;

    fn id(n: u8) -> CoreId {
        CoreId::from_bytes([n; 16])
    }

    #[test]
    fn all_unique_empty_core_ids_is_true() {
        assert!(all_unique(std::iter::empty::<CoreId>()));
    }

    #[test]
    fn all_unique_distinct_core_ids_is_true() {
        let ids = [id(1), id(2), id(3)];
        assert!(all_unique(ids));
    }

    #[test]
    fn all_unique_repeated_core_id_is_false() {
        let ids = [id(1), id(2), id(1)];
        assert!(!all_unique(ids));
    }

    #[test]
    fn all_unique_empty_tuple_keys_is_true() {
        assert!(all_unique(std::iter::empty::<(i64, &str)>()));
    }

    #[test]
    fn all_unique_distinct_tuple_keys_is_true() {
        let keys = [(1, "a"), (2, "b"), (1, "c")];
        assert!(all_unique(keys));
    }

    #[test]
    fn all_unique_repeated_tuple_key_is_false() {
        let keys = [(1, "a"), (2, "b"), (1, "a")];
        assert!(!all_unique(keys));
    }

    #[test]
    fn first_seen_keeps_first_order() {
        let c = id(3);
        let a = id(1);
        let b = id(2);
        assert_eq!(first_seen(&[c, a, c, b]), vec![c, a, b]);
    }

    #[test]
    fn first_seen_empty_is_empty() {
        assert_eq!(first_seen::<CoreId>(&[]), Vec::<CoreId>::new());
    }

    #[test]
    fn tick_count_zero_is_none() {
        assert_eq!(tick_count(0), None);
    }

    #[test]
    fn tick_count_one_is_some_one() {
        assert_eq!(tick_count(1), NonZeroU32::new(1));
    }

    #[test]
    fn tick_count_u32_max_is_some() {
        assert_eq!(tick_count(u32::MAX as usize), NonZeroU32::new(u32::MAX));
    }

    #[cfg(target_pointer_width = "64")]
    #[test]
    fn tick_count_above_u32_max_is_none() {
        assert_eq!(tick_count(u32::MAX as usize + 1), None);
    }
}
