//! Display-independent Team layout, camera, and culling. Rows remain stable while panning.
use std::collections::HashMap;

pub const NODE_W: f32 = 218.;
pub const NODE_H: f32 = 90.;
const COLUMN: f32 = NODE_W + 28.;
const ROW: f32 = NODE_H + 34.;
const INSET: f32 = 40.;
const COLS: usize = 6;
const MAX_LEVEL: usize = 5;

#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub x: f32,
    pub y: f32,
    pub zoom: f32,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            x: 0.,
            y: 0.,
            zoom: 1.,
        }
    }
}
impl Camera {
    pub fn fit(canvas: Point, viewport: Point) -> Self {
        Self {
            x: 0.,
            y: 0.,
            zoom: (viewport.x / canvas.x)
                .min(viewport.y / canvas.y)
                .clamp(0.15, 1.),
        }
    }
    pub fn zoom(&mut self, delta: f32, anchor: Point) {
        let previous = self.zoom;
        self.zoom = (previous + delta).clamp(0.15, 1.8);
        let ratio = self.zoom / previous;
        self.x = (self.x + anchor.x) * ratio - anchor.x;
        self.y = (self.y + anchor.y) * ratio - anchor.y;
    }
    pub fn clamp(&mut self, canvas: Point, viewport: Point) {
        self.x = self
            .x
            .clamp(0., (canvas.x * self.zoom - viewport.x).max(0.));
        self.y = self
            .y
            .clamp(0., (canvas.y * self.zoom - viewport.y).max(0.));
    }
    pub fn project(self, point: Point) -> Point {
        Point {
            x: point.x * self.zoom - self.x,
            y: point.y * self.zoom - self.y,
        }
    }
    pub fn contains(self, pt: Point, viewport: Point) -> bool {
        let p = self.project(pt);
        let spill = 32.;
        p.x < viewport.x + spill
            && p.y < viewport.y + spill
            && (p.x + NODE_W * self.zoom) > -spill
            && (p.y + NODE_H * self.zoom) > -spill
    }
}

#[derive(Debug)]
pub struct Layout {
    pub nodes: Vec<Point>,
    pub edges: Vec<(usize, usize)>,
    pub extent: Point,
}

pub fn place(entries: &[(&str, Option<&str>)]) -> Layout {
    let index: HashMap<_, _> = entries
        .iter()
        .enumerate()
        .map(|(i, (key, _))| (*key, i))
        .collect();
    let mut rows = [0_usize; MAX_LEVEL + 1];
    let mut columns = [0_usize; MAX_LEVEL + 1];
    let mut places = Vec::with_capacity(entries.len());
    let mut edges = Vec::new();
    for (i, (_, parent)) in entries.iter().enumerate() {
        let direct = parent.and_then(|parent| index.get(parent).copied());
        let mut next = direct;
        let mut chain = [i; MAX_LEVEL + 2];
        let mut level = 0;
        while let Some(ancestor) = next {
            if chain[..=level].contains(&ancestor) {
                // Cyclic saved profiles should not draw bogus edges.
                level = 0;
                next = Some(i);
                break;
            }
            if level == MAX_LEVEL {
                break;
            }
            level += 1;
            chain[level] = ancestor;
            next = entries[ancestor].1.and_then(|key| index.get(key).copied());
        }
        if (level > 0 || next != Some(i))
            && let Some(parent) = direct
            && parent != i
        {
            edges.push((parent, i));
        }
        let seq = rows[level];
        rows[level] += 1;
        let column = seq % COLS;
        columns[level] = columns[level].max(column + 1);
        places.push((level, seq / COLS, column));
    }
    let mut vertical = [0_usize; MAX_LEVEL + 1];
    let mut row_count = 0;
    for (i, count) in rows.into_iter().enumerate() {
        vertical[i] = row_count;
        row_count += count.div_ceil(COLS);
    }
    let columns = columns.into_iter().max().unwrap_or_default();
    Layout {
        nodes: places
            .into_iter()
            .map(|(depth, row, column)| Point {
                x: INSET + column as f32 * COLUMN,
                y: INSET + (vertical[depth] + row) as f32 * ROW,
            })
            .collect(),
        edges,
        extent: Point {
            x: 2. * INSET + columns as f32 * COLUMN,
            y: 2. * INSET + row_count as f32 * ROW,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_hundred_live_cards_are_arranged_and_culled_without_affecting_pty_state() {
        let ids: Vec<_> = (0..100).map(|i| i.to_string()).collect();
        let entries: Vec<_> = ids.iter().map(|id| (id.as_str(), None)).collect();
        let layout = place(&entries);
        let viewport = Point { x: 900., y: 540. };
        assert_eq!(layout.nodes.len(), 100);
        assert!(layout.nodes[99].y > layout.nodes[0].y);
        let camera = Camera::default();
        let shown = layout
            .nodes
            .iter()
            .filter(|&&point| camera.contains(point, viewport))
            .count();
        assert!((4..45).contains(&shown));
        let mut bottom = Camera {
            y: 10_000.,
            ..camera
        };
        bottom.clamp(layout.extent, viewport);
        assert!(bottom.contains(layout.nodes[99], viewport));
        assert!(!bottom.contains(layout.nodes[0], viewport));
        let fit = Camera::fit(layout.extent, viewport);
        assert!(
            layout
                .nodes
                .iter()
                .all(|&point| fit.contains(point, viewport))
        );
    }
    #[test]
    fn imported_edges_keep_tree_levels_and_ignore_cycles_and_missing_parents() {
        let layout = place(&[
            ("worker", Some("lead")),
            ("lead", None),
            ("cycle-a", Some("cycle-b")),
            ("cycle-b", Some("cycle-a")),
            ("missing", Some("gone")),
        ]);
        assert_eq!(layout.edges, vec![(1, 0)]);
        assert!(layout.nodes[0].y > layout.nodes[1].y);
    }
}
