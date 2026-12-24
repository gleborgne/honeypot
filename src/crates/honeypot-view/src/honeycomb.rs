//! The geometry of a honeycomb: hexagons with a corner on top, in rows shifted by half a cell.

/// How much of each side its two round corners take.
const SOFT: f32 = 0.16;

/// A round corner: the side stops at `from`, and goes on at `to`, bent by `corner`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Corner {
    pub from: (f32, f32),
    pub corner: (f32, f32),
    pub to: (f32, f32),
}

/// The six corners of a hexagon of this radius, around (0, 0).
pub fn outline(radius: f32) -> [Corner; 6] {
    let corner = |i: usize| {
        let angle = (60. * i as f32 - 90.).to_radians();
        (radius * angle.cos(), radius * angle.sin())
    };
    let toward =
        |a: (f32, f32), b: (f32, f32)| (a.0 + (b.0 - a.0) * SOFT, a.1 + (b.1 - a.1) * SOFT);
    std::array::from_fn(|i| Corner {
        from: toward(corner(i), corner(i + 5)),
        corner: corner(i),
        to: toward(corner(i), corner(i + 1)),
    })
}

/// How wide a hexagon of this radius is. It is twice its radius high.
pub fn width(radius: f32) -> f32 {
    radius * 3f32.sqrt()
}

/// The place of a cell: `q` to the right, `r` down, each row half a cell further right.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cell {
    pub q: i32,
    pub r: i32,
}

impl Cell {
    pub const CENTER: Self = Self { q: 0, r: 0 };

    /// The middle of the cell, seen from the middle of [`Self::CENTER`].
    pub fn middle(self, radius: f32) -> (f32, f32) {
        let (q, r) = (self.q as f32, self.r as f32);
        (width(radius) * (q + r / 2.), 1.5 * radius * r)
    }

    /// 0 at the center, then more and more: the order in which the cells appear.
    pub fn distance(self) -> usize {
        (self.q.unsigned_abs() + self.r.unsigned_abs()) as usize
    }
}

/// The cells around the center whose middle is `left` to its left at most, and `right` to its
/// right, in the rows from `-rows` to `rows`.
pub fn cells(radius: f32, left: f32, right: f32, rows: i32) -> Vec<Cell> {
    let reach = ((left.max(right) / width(radius)).ceil() as i32) + rows;
    (-rows..=rows)
        .flat_map(|r| (-reach..=reach).map(move |q| Cell { q, r }))
        .filter(|cell| {
            let x = cell.middle(radius).0;
            -left <= x && x <= right
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hexagon_stands_on_a_corner() {
        let [top, right, ..] = outline(10.);
        assert!(top.corner.0.abs() < 0.001 && (top.corner.1 + 10.).abs() < 0.001);
        assert!((right.corner.0 - width(10.) / 2.).abs() < 0.001);
        // The corner is cut on both sides, by the same amount.
        assert!((top.from.0 + top.to.0).abs() < 0.001 && top.to.1 > top.corner.1);
    }

    #[test]
    fn neighbours_touch() {
        let radius = 50.;
        for (q, r) in [(1, 0), (0, 1), (-1, 1), (-1, 0), (0, -1), (1, -1)] {
            let (x, y) = Cell { q, r }.middle(radius);
            assert!((x.hypot(y) - width(radius)).abs() < 0.01, "{q} {r}");
        }
    }

    #[test]
    fn the_cells_fill_the_place_asked_for() {
        let found = cells(50., 100., 200., 2);
        assert!(found.contains(&Cell::CENTER));
        assert!(found.iter().all(|c| c.r.abs() <= 2));
        let xs = found.iter().map(|c| c.middle(50.).0);
        assert!(xs.clone().all(|x| (-100. ..=200.).contains(&x)));
        // Row 0: from -86 to 173.
        assert_eq!(found.iter().filter(|c| c.r == 0).count(), 4);
        assert_eq!(cells(50., 0., 0., 0), [Cell::CENTER]);
    }
}
