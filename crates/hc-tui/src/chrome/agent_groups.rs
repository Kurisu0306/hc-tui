// Derived from the herdr fork's src/client/shell/agent_groups.rs (Apache-2.0).
//! Grouping of the agents list by space name.
//!
//! A group is a run of agents whose spaces show the same name. Spaces that share a name are
//! one group, wherever they sit in the spaces list.

/// Marks the rows that start a new space. Empty when the rows span fewer than two spaces, where
/// a lone header would repeat what every row already says.
pub(crate) fn group_starts<K: PartialEq>(keys: impl Iterator<Item = K>) -> Vec<bool> {
    let keys = keys.collect::<Vec<_>>();
    let starts = (0..keys.len())
        .map(|index| index == 0 || keys[index] != keys[index - 1])
        .collect::<Vec<_>>();
    if starts.iter().filter(|start| **start).count() < 2 {
        return Vec::new();
    }
    starts
}

/// For each key, the position at which that key first appeared.
pub(crate) fn first_appearance_ranks<K: PartialEq>(keys: impl Iterator<Item = K>) -> Vec<usize> {
    let mut seen = Vec::new();
    keys.map(|key| {
        seen.iter()
            .position(|known| *known == key)
            .unwrap_or_else(|| {
                seen.push(key);
                seen.len() - 1
            })
    })
    .collect()
}

/// Moves each item next to the first item of its rank, keeping every other relative order.
/// Same-named spaces need not be neighbours in the spaces list, but they are one group here.
pub(crate) fn gather_by_rank<T>(items: &mut Vec<T>, ranks: Vec<usize>) {
    if ranks.is_sorted() {
        return;
    }
    let mut ranked = std::mem::take(items)
        .into_iter()
        .zip(ranks)
        .collect::<Vec<_>>();
    ranked.sort_by_key(|(_, rank)| *rank);
    *items = ranked.into_iter().map(|(item, _)| item).collect();
}

/// The blank lines between two neighbouring entries of a grouped list, each given as whether it
/// is a space header. A header sits right above its first row, is kept at least one blank line
/// away from the rows of the space before it, and stacks on a folded space's header.
pub(crate) fn gap_between(header: bool, next_header: bool, row_gap: u16) -> u16 {
    match (header, next_header) {
        (true, _) => 0,
        (false, true) => row_gap.max(1),
        (false, false) => row_gap,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starts_mark_each_run_of_one_space() {
        assert_eq!(
            group_starts(["a", "a", "b", "a"].into_iter()),
            [true, false, true, true]
        );
    }

    #[test]
    fn one_space_gets_no_header() {
        assert!(group_starts(["a", "a"].into_iter()).is_empty());
        assert!(group_starts(std::iter::empty::<&str>()).is_empty());
    }

    #[test]
    fn gathering_joins_separated_runs_without_reordering_the_rest() {
        let mut items = vec!["home-1", "work-1", "home-2", "play-1", "work-2"];
        let ranks = first_appearance_ranks(items.iter().map(|item| &item[..4]));
        assert_eq!(ranks, [0, 1, 0, 2, 1]);

        gather_by_rank(&mut items, ranks);

        assert_eq!(items, ["home-1", "home-2", "work-1", "work-2", "play-1"]);
    }

    #[test]
    fn a_header_hugs_its_rows_and_keeps_away_from_the_space_before() {
        // row → row, row → header, header → row, folded header → header
        assert_eq!(gap_between(false, false, 0), 0);
        assert_eq!(gap_between(false, false, 2), 2);
        assert_eq!(gap_between(false, true, 0), 1);
        assert_eq!(gap_between(false, true, 2), 2);
        assert_eq!(gap_between(true, false, 2), 0);
        assert_eq!(gap_between(true, true, 2), 0);
    }
}
