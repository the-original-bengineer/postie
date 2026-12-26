//! Where the events of a day stand beside each other.

/// What stands where: which column of how many, and over how many of them it reaches.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Spot {
    pub at: usize,
    pub of: usize,
    pub over: usize,
}

/// A place for each of these times, from and till. Those that meet share the width, and one with nothing at its right takes that as well.
pub fn spots(times: &[(u32, u32)]) -> Vec<Spot> {
    let mut order: Vec<usize> = (0..times.len()).collect();
    order.sort_by_key(|n| (times[*n].0, std::cmp::Reverse(times[*n].1)));
    let mut all = vec![Spot::default(); times.len()];
    let mut group: Vec<usize> = vec![];
    let mut till = 0;
    let close = |group: &mut Vec<usize>, all: &mut Vec<Spot>| {
        let mut ends: Vec<u32> = vec![];
        for n in group.iter() {
            let (from, till) = times[*n];
            let at = ends.iter().position(|end| *end <= from).unwrap_or(ends.len());
            if at == ends.len() { ends.push(till) } else { ends[at] = till }
            all[*n].at = at;
        }
        for n in group.iter() {
            let (spot, (from, till)) = (all[*n], times[*n]);
            let next = group.iter().filter(|other| all[**other].at > spot.at && times[**other].0 < till && times[**other].1 > from).map(|other| all[*other].at).min().unwrap_or(ends.len());
            (all[*n].of, all[*n].over) = (ends.len(), next - spot.at);
        }
        group.clear();
    };
    for n in order {
        if times[n].0 >= till {
            close(&mut group, &mut all);
        }
        till = till.max(times[n].1);
        group.push(n);
    }
    close(&mut group, &mut all);
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn puts_events_beside_each_other() {
        let spot = |at, of, over| Spot { at, of, over };
        assert_eq!(spots(&[(0, 60), (60, 120)]), [spot(0, 1, 1), spot(0, 1, 1)]);
        assert_eq!(spots(&[(30, 90), (0, 60)]), [spot(1, 2, 1), spot(0, 2, 1)]);
        // The third stands under the second, and the last has room to its right.
        assert_eq!(spots(&[(0, 120), (0, 60), (60, 120), (0, 30), (200, 300)]), [spot(0, 3, 1), spot(1, 3, 1), spot(1, 3, 2), spot(2, 3, 1), spot(0, 1, 1)]);
        assert!(spots(&[]).is_empty());
    }
}
