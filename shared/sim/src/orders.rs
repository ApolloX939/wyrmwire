//! Where ordered colonists go: each gets its own tile, so a group doesn't
//! stack up at the destination, and a line order spreads them evenly
//! along a line, matched so their paths don't cross.

use crate::map::TilePos;

/// `count` tiles spread evenly from `from` to `to`, both ends included
/// (just `from` for one).
pub fn line_slots(from: TilePos, to: TilePos, count: usize) -> Vec<TilePos> {
    match count {
        0 => Vec::new(),
        1 => vec![from],
        _ => {
            let last = count as i64 - 1;
            (0..count as i64)
                .map(|i| {
                    TilePos::new(
                        between(from.x, to.x, i, last),
                        between(from.y, to.y, i, last),
                    )
                })
                .collect()
        }
    }
}

/// The point `i` of `last` steps from `a` to `b`, rounded to the nearest
/// whole tile, halves away from `a`. Integer math, so every machine agrees.
fn between(a: i32, b: i32, i: i64, last: i64) -> i32 {
    let offset = i64::from(b - a) * i;
    let rounded = if offset >= 0 {
        (2 * offset + last) / (2 * last)
    } else {
        -((-2 * offset + last) / (2 * last))
    };
    a + rounded as i32
}

/// Matches colonists (id and position) to the slots of a line from `from`
/// to `to`, in order along it, so their paths don't cross. Returns each
/// colonist's slot, in the order given.
pub fn match_to_slots<Id: Copy + Ord>(
    colonists: &[(Id, TilePos)],
    from: TilePos,
    to: TilePos,
    slots: &[TilePos],
) -> Vec<(Id, TilePos)> {
    let (dx, dy) = (i64::from(to.x - from.x), i64::from(to.y - from.y));
    // How far along the line each colonist is.
    let along = |pos: TilePos| i64::from(pos.x - from.x) * dx + i64::from(pos.y - from.y) * dy;
    let mut order: Vec<(i64, Id)> = colonists
        .iter()
        .map(|&(id, pos)| (along(pos), id))
        .collect();
    order.sort_unstable();
    colonists
        .iter()
        .map(|&(id, _)| {
            let rank = order
                .iter()
                .position(|&(_, other)| other == id)
                .expect("every colonist is in the order");
            (id, slots[rank])
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(x: i32, y: i32) -> TilePos {
        TilePos::new(x, y)
    }

    #[test]
    fn slots_spread_evenly_and_include_both_ends() {
        assert_eq!(
            line_slots(p(10, 20), p(16, 20), 4),
            [p(10, 20), p(12, 20), p(14, 20), p(16, 20)]
        );
        assert_eq!(line_slots(p(0, 0), p(4, 4), 3), [p(0, 0), p(2, 2), p(4, 4)]);
        assert_eq!(line_slots(p(5, 5), p(9, 9), 1), [p(5, 5)]);
        assert!(line_slots(p(5, 5), p(9, 9), 0).is_empty());
    }

    #[test]
    fn colonists_take_the_slots_in_order_along_the_line() {
        let from = p(0, 10);
        let to = p(9, 10);
        let slots = line_slots(from, to, 3);
        // Left to right: 2, 3, 1. The middle slot, 4.5, rounds to 5.
        let colonists = [(1, p(8, 0)), (2, p(1, 0)), (3, p(4, 0))];
        assert_eq!(
            match_to_slots(&colonists, from, to, &slots),
            [(1, p(9, 10)), (2, p(0, 10)), (3, p(5, 10))]
        );
    }

    #[test]
    fn ties_along_the_line_go_by_id() {
        let from = p(0, 0);
        let to = p(4, 0);
        let slots = line_slots(from, to, 2);
        let colonists = [(7, p(2, 5)), (3, p(2, 9))];
        assert_eq!(
            match_to_slots(&colonists, from, to, &slots),
            [(7, p(4, 0)), (3, p(0, 0))]
        );
    }
}
