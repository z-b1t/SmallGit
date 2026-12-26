//! Keep parent columns stable between adjacent rows. Each row owns the
//! segments up to its lower boundary, so virtualized rows can paint independently.
use crate::git::Commit;

#[derive(Default, Debug)]
pub struct Row {
    pub column: usize,
    pub color: usize,
    pub incoming: Vec<usize>,
    pub edges: Vec<(usize, usize, usize)>,
}
pub const VISIBLE: usize = 10;
pub fn layout(commits: &mut [Commit], head: &str) {
    let mut lanes: Vec<(String, usize)> = Vec::new();
    let mut next_color = 0;
    if !head.is_empty() {
        lanes.push((head.into(), 0));
        next_color = 1;
    }
    for c in commits {
        let col = lanes
            .iter()
            .position(|(id, _)| *id == c.oid)
            .unwrap_or(lanes.len());
        let color = lanes.get(col).map(|a| a.1).unwrap_or_else(|| {
            next_color += 1;
            next_color - 1
        });
        let mut row = Row {
            column: col,
            color,
            incoming: lanes.iter().take(VISIBLE).map(|a| a.1).collect(),
            edges: Vec::new(),
        };
        if col < lanes.len() {
            lanes.remove(col);
        }
        for (idx, parent) in c.parents.iter().enumerate() {
            if !lanes.iter().any(|(id, _)| id == parent) {
                let shade = if idx == 0 {
                    color
                } else {
                    next_color += 1;
                    next_color - 1
                };
                lanes.insert((col + idx).min(lanes.len()), (parent.clone(), shade));
            }
        }
        for (from, &shade) in row.incoming.iter().enumerate() {
            if from != col
                && let Some(to) = lanes.iter().position(|v| v.1 == shade)
            {
                row.edges.push((from, to, shade));
            }
        }
        for parent in &c.parents {
            if let Some(to) = lanes.iter().position(|(id, _)| id == parent) {
                row.edges.push((col, to, lanes[to].1));
            }
        }
        c.graph = row;
    }
}
