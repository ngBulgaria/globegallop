//! Herds (M15 E): riders grouped along the endless road. Everyone rides in
//! a herd of 5-10; bots only ride in herds with a person.
//!
//! A herd is a run of riders along the road with no gap over [`HERD_GAP`]
//! between neighbours. Used by the server (bots, joining) and offline;
//! nothing here is sent.

use crate::rider::Rider;
use crate::tuning::HERD_GAP;

#[derive(Debug, Clone, PartialEq)]
pub struct Herd {
    /// Rider indices, from the tail (rearmost) to the head (frontmost).
    pub members: Vec<usize>,
    /// Road positions of the rearmost and the frontmost rider.
    pub tail: f64,
    pub head: f64,
}

impl Herd {
    pub fn len(&self) -> usize {
        self.members.len()
    }

    pub fn is_empty(&self) -> bool {
        self.members.is_empty()
    }

    pub fn contains(&self, i: usize) -> bool {
        self.members.contains(&i)
    }

    /// Road length from the tail to the head.
    pub fn span(&self) -> f32 {
        (self.head - self.tail) as f32
    }

    /// How far road position `s` is from this herd (0 inside it).
    pub fn distance_to(&self, s: f64) -> f32 {
        if s < self.tail {
            (self.tail - s) as f32
        } else if s > self.head {
            (s - self.head) as f32
        } else {
            0.0
        }
    }

    /// Rider `i`'s place counted from the tail (0 = rearmost), if a member.
    pub fn rank(&self, i: usize) -> Option<usize> {
        self.members.iter().position(|&m| m == i)
    }
}

/// Groups the riders `who` picks (by index) into herds, from the rearmost.
/// Riders on foot count where they are.
pub fn herds(riders: &[Rider], who: impl Fn(usize) -> bool) -> Vec<Herd> {
    let mut idx: Vec<usize> = (0..riders.len()).filter(|&i| who(i)).collect();
    idx.sort_by(|&a, &b| riders[a].s.total_cmp(&riders[b].s).then(a.cmp(&b)));
    let mut out: Vec<Herd> = Vec::new();
    for i in idx {
        let s = riders[i].s;
        match out.last_mut() {
            Some(h) if s - h.head <= HERD_GAP as f64 => {
                h.members.push(i);
                h.head = s;
            }
            _ => out.push(Herd {
                members: vec![i],
                tail: s,
                head: s,
            }),
        }
    }
    out
}

/// The herds holding at least one of `persons` (rider indices), the front
/// herd first: the one holding the person with the most progress. The rest
/// follow by how far behind the front herd's head they are (herds ahead of
/// it come last, as if furthest behind), so the last is the rearmost herd.
pub fn person_herds(riders: &[Rider], persons: &[usize]) -> Vec<Herd> {
    let first = persons.iter().copied().max_by(|&a, &b| {
        riders[a]
            .odometer
            .total_cmp(&riders[b].odometer)
            .then(b.cmp(&a))
    });
    let Some(first) = first else {
        return Vec::new();
    };
    let mut list: Vec<Herd> = herds(riders, |_| true)
        .into_iter()
        .filter(|h| persons.iter().any(|&p| h.contains(p)))
        .collect();
    let Some(front) = list.iter().position(|h| h.contains(first)) else {
        return list;
    };
    let head = list[front].head;
    let behind = |h: &Herd| {
        if h.contains(first) {
            f64::NEG_INFINITY
        } else if h.head <= head {
            head - h.head
        } else {
            f64::INFINITY // ahead of the front herd: placed last
        }
    };
    list.sort_by(|a, b| {
        behind(a)
            .total_cmp(&behind(b))
            .then(a.tail.total_cmp(&b.tail))
    });
    list
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(positions: &[f64]) -> Vec<Rider> {
        positions
            .iter()
            .enumerate()
            .map(|(k, &s)| Rider::new(k as u32 + 1, s, 0.0))
            .collect()
    }

    #[test]
    fn riders_group_by_the_gap() {
        // 3 alone; 0, 1, 2 together; 4 and 5 together far down the road.
        let far = 4_000_000.0;
        let riders = at(&[100.0, 150.0, 240.0, 600.0, far, far + 30.0]);
        let hs = herds(&riders, |_| true);
        let members: Vec<Vec<usize>> = hs.iter().map(|h| h.members.clone()).collect();
        assert_eq!(members, vec![vec![0, 1, 2], vec![3], vec![4, 5]]);
        assert_eq!((hs[0].tail, hs[0].head), (100.0, 240.0));
        assert_eq!(hs[0].span(), 140.0);
        assert_eq!(hs[2].span(), 30.0);
        // Filtering riders out.
        assert_eq!(herds(&riders, |i| i == 3).len(), 1);
        assert!(herds(&riders, |_| false).is_empty());
    }

    #[test]
    fn distance_to_a_herd_and_rank_from_the_tail() {
        let riders = at(&[100.0, 150.0, 200.0]);
        let h = &herds(&riders, |_| true)[0];
        assert_eq!(h.distance_to(120.0), 0.0);
        assert_eq!(h.distance_to(260.0), 60.0);
        assert_eq!(h.distance_to(40.0), 60.0);
        assert_eq!(h.rank(0), Some(0));
        assert_eq!(h.rank(2), Some(2));
    }

    #[test]
    fn the_front_herd_holds_the_first_person() {
        // Herds at 100, 600 and 1200 m (first person: most progress, at
        // 1200); a person in each.
        let mut riders = at(&[100.0, 120.0, 600.0, 620.0, 1200.0, 1220.0]);
        riders[4].odometer = 9000.0;
        riders[0].odometer = 100.0;
        riders[2].odometer = 4000.0;
        let ordered = person_herds(&riders, &[0, 2, 4]);
        assert_eq!(ordered.len(), 3);
        // Front at 1200; then 600, then 100.
        assert_eq!(ordered[0].tail, 1200.0);
        assert_eq!(ordered[1].tail, 600.0);
        assert_eq!(ordered[2].tail, 100.0);
        // A herd of bots only doesn't count.
        assert_eq!(person_herds(&riders, &[2]).len(), 1);
        assert!(person_herds(&riders, &[]).is_empty());
    }
}
