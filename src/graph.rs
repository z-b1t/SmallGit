//! Keep parent columns stable between adjacent rows. Each row owns the
//! segments up to its lower boundary, so virtualized rows can paint independently.
use crate::git::Commit;
use std::collections::{HashMap, VecDeque};

#[derive(Default, Debug, PartialEq, Eq)]
pub struct Row {
    pub column: usize,
    pub color: usize,
    pub incoming: Vec<usize>,
    pub edges: Vec<(usize, usize, usize)>,
}
pub const VISIBLE: usize = 10;
// Carry the pending parents across page boundaries. Narrow graphs use a short
// linear search. On wide graphs an absolute position keeps front pops O(1).
#[derive(Clone, Default, Debug)]
pub struct Layout {
    lanes: VecDeque<(String, usize)>,
    positions: HashMap<String, usize>,
    origin: usize,
    next_color: usize,
}

impl Layout {
    pub fn new(head: &str) -> Self {
        let mut layout = Self::default();
        if !head.is_empty() {
            layout.lanes.push_back((head.into(), 0));
            layout.next_color = 1;
        }
        layout
    }
    fn find(&self, oid: &str) -> Option<usize> {
        if self.positions.is_empty() {
            self.lanes.iter().position(|(id, _)| id == oid)
        } else {
            self.positions.get(oid).map(|p| p - self.origin)
        }
    }
    fn reindex(&mut self, first: usize) {
        if self.positions.is_empty() && self.lanes.len() < 32 {
            return;
        }
        let first = if self.positions.is_empty() { 0 } else { first };
        for (i, (oid, _)) in self.lanes.iter().enumerate().skip(first) {
            if let Some(slot) = self.positions.get_mut(oid) {
                *slot = self.origin + i;
            } else {
                self.positions.insert(oid.clone(), self.origin + i);
            }
        }
    }
    fn color(&mut self) -> usize {
        let color = self.next_color;
        self.next_color += 1;
        color
    }
    pub fn extend(&mut self, commits: &mut [Commit]) {
        for c in commits {
            let col = self.find(&c.oid).unwrap_or(self.lanes.len());
            let color = match self.lanes.get(col) {
                Some(lane) => lane.1,
                None => self.color(),
            };
            let mut row = Row {
                column: col,
                color,
                incoming: self.lanes.iter().take(VISIBLE).map(|a| a.1).collect(),
                edges: Vec::with_capacity(self.lanes.len().min(VISIBLE) + c.parents.len()),
            };
            // Continuing a branch neither inserts nor shifts any other column.
            if col < self.lanes.len()
                && let [parent] = c.parents.as_slice()
                && self.find(parent).is_none()
            {
                if !self.positions.is_empty() {
                    self.positions.remove(&c.oid);
                    self.positions.insert(parent.clone(), self.origin + col);
                }
                self.lanes[col].0.clone_from(parent);
            } else {
                if col < self.lanes.len() {
                    self.lanes.remove(col);
                    self.positions.remove(&c.oid);
                    if col == 0 {
                        self.origin += 1;
                    } else {
                        self.reindex(col);
                    }
                }
                for (idx, parent) in c.parents.iter().enumerate() {
                    if self.find(parent).is_none() {
                        let shade = if idx == 0 { color } else { self.color() };
                        let at = (col + idx).min(self.lanes.len());
                        self.lanes.insert(at, (parent.clone(), shade));
                        self.reindex(at);
                    }
                }
            }
            for (from, &shade) in row.incoming.iter().enumerate() {
                if from != col
                    && let Some(to) = self.lanes.iter().position(|v| v.1 == shade)
                {
                    row.edges.push((from, to, shade));
                }
            }
            for parent in &c.parents {
                if let Some(to) = self.find(parent) {
                    row.edges.push((col, to, self.lanes[to].1));
                }
            }
            c.graph = row;
        }
    }
}

pub fn layout(commits: &mut [Commit], head: &str) {
    Layout::new(head).extend(commits);
}
