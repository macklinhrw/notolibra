//! The lesson graph's layout: atoms in columns by depth (an atom sits right
//! of everything it requires), rows ordered by the lesson's sequence and
//! then by where their prerequisites are, to keep edges short. Cycles are
//! tolerated: an edge that would close one is still drawn, but doesn't
//! push its atom further right.
//!
//! **The lesson's graph** ([`lesson_graph`]) has its atoms, tests and
//! assignments (November 2, 2026): a test or an assignment sits right of
//! the skills it tests, with an edge from each.

use crate::atom::Atom;
use crate::library::LessonData;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Node {
    pub atom: usize,
    pub column: usize,
    pub row: usize,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layout {
    /// One per atom, in atom order.
    pub nodes: Vec<Node>,
    /// `(from, to)` atom indices: `to` requires `from`.
    pub edges: Vec<(usize, usize)>,
    pub columns: usize,
    pub rows: usize,
}

/// A lesson's atoms.
pub fn layout(atoms: &[Atom], sequence: &[String]) -> Layout {
    let items: Vec<(String, Vec<String>)> = atoms.iter().map(|a| (a.title.clone(), a.requires.clone())).collect();
    layout_items(&items, sequence)
}

/// Any items, each `(title, the titles it requires)`: a lesson's atoms and
/// then its tests (a test requires the skills it tests, so it sits right
/// of them). Nodes are in `items`' order.
pub fn layout_items(items: &[(String, Vec<String>)], sequence: &[String]) -> Layout {
    let n = items.len();
    // Names looked up once each (a course of 10,000 cards compared names
    // in its sort for 25 s).
    let key = |name: &str| name.trim().to_lowercase();
    let mut by_name: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for (i, (title, _)) in items.iter().enumerate() {
        by_name.entry(key(title)).or_insert(i);
    }
    let index = |name: &str| by_name.get(&key(name)).copied();
    let requires: Vec<Vec<usize>> = items
        .iter()
        .enumerate()
        .map(|(i, (_, needs))| {
            let mut r: Vec<usize> = needs.iter().filter_map(|name| index(name)).filter(|&j| j != i).collect();
            r.sort_unstable();
            r.dedup();
            r
        })
        .collect();
    let edges: Vec<(usize, usize)> = requires.iter().enumerate().flat_map(|(to, from)| from.iter().map(move |&f| (f, to))).collect();

    // Depth: the longest chain of requirements below an atom.
    let mut depth: Vec<Option<usize>> = vec![None; n];
    fn visit(i: usize, requires: &[Vec<usize>], depth: &mut [Option<usize>], visiting: &mut Vec<bool>) -> usize {
        if let Some(d) = depth[i] {
            return d;
        }
        visiting[i] = true;
        // An edge back to an atom still being visited closes a cycle: it adds no depth.
        let mut d = 0;
        for &r in &requires[i] {
            if !visiting[r] {
                d = d.max(visit(r, requires, depth, visiting) + 1);
            }
        }
        visiting[i] = false;
        depth[i] = Some(d);
        d
    }
    let mut visiting = vec![false; n];
    for i in 0..n {
        visit(i, &requires, &mut depth, &mut visiting);
    }
    let depth: Vec<usize> = depth.into_iter().map(|d| d.unwrap_or(0)).collect();
    let columns = depth.iter().max().map_or(0, |d| d + 1);

    // Rows: the sequence's order, then by the prerequisites' mean row.
    let mut in_sequence: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for (p, name) in sequence.iter().enumerate() {
        in_sequence.entry(key(name)).or_insert(p);
    }
    let seq_of: Vec<usize> = items.iter().map(|(title, _)| in_sequence.get(&key(title)).copied().unwrap_or(usize::MAX)).collect();
    let lower: Vec<String> = items.iter().map(|(title, _)| title.to_lowercase()).collect();
    let seq = |i: usize| seq_of[i];
    let mut row = vec![0usize; n];
    let mut rows = 0;
    for column in 0..columns {
        let mut here: Vec<usize> = (0..n).filter(|&i| depth[i] == column).collect();
        let weight = |i: usize| -> f64 {
            let placed: Vec<usize> = requires[i].iter().filter(|&&r| depth[r] < column).map(|&r| row[r]).collect();
            if placed.is_empty() { f64::MAX } else { placed.iter().sum::<usize>() as f64 / placed.len() as f64 }
        };
        let weights: std::collections::HashMap<usize, f64> = here.iter().map(|&i| (i, weight(i))).collect();
        here.sort_by(|&a, &b| {
            seq(a)
                .cmp(&seq(b))
                .then(weights[&a].partial_cmp(&weights[&b]).unwrap_or(std::cmp::Ordering::Equal))
                .then_with(|| lower[a].cmp(&lower[b]))
        });
        for (r, &i) in here.iter().enumerate() {
            row[i] = r;
        }
        rows = rows.max(here.len());
    }
    Layout { nodes: (0..n).map(|i| Node { atom: i, column: depth[i], row: row[i] }).collect(), edges, columns, rows }
}

/// A node of the lesson's graph.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GraphItem {
    Atom(usize),
    Test(usize),
    Assignment(usize),
}

/// The lesson's graph: its items (atoms, then tests, then assignments) and
/// their layout, `Layout::nodes[i]` placing `items[i]`; an edge `(from,
/// to)` means `to` requires (or tests) `from`.
pub fn lesson_graph(data: &LessonData) -> (Vec<GraphItem>, Layout) {
    // Keyed by path, so a test or assignment named like a skill stays apart.
    let path_of = |name: &str| data.atom_named(name).map(|i| data.atoms[i].path.clone());
    let mut items: Vec<GraphItem> = Vec::new();
    let mut keyed: Vec<(String, Vec<String>)> = Vec::new();
    for (i, a) in data.atoms.iter().enumerate() {
        items.push(GraphItem::Atom(i));
        keyed.push((a.path.clone(), a.requires.iter().filter_map(|r| path_of(r)).collect()));
    }
    for (i, t) in data.tests.iter().enumerate() {
        items.push(GraphItem::Test(i));
        keyed.push((t.path.clone(), t.tests.iter().filter_map(|s| path_of(s)).collect()));
    }
    for (i, a) in data.assignments.iter().enumerate() {
        items.push(GraphItem::Assignment(i));
        keyed.push((a.path.clone(), a.tests.iter().filter_map(|s| path_of(s)).collect()));
    }
    let sequence: Vec<String> = data.lesson.sequence.iter().filter_map(|s| path_of(s)).collect();
    (items, layout_items(&keyed, &sequence))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::atom::{Kind, new_note};

    fn atom(title: &str, requires: &[&str]) -> Atom {
        let requires: Vec<String> = requires.iter().map(|r| r.to_string()).collect();
        Atom::parse(&format!("Learning/L/{title}.md"), &new_note(Kind::Skill, title, "L", &requires, None)).unwrap()
    }

    #[test]
    fn columns_follow_requirements() {
        let atoms = vec![
            atom("Chain and product", &["Chain rule", "Product rule"]),
            atom("Chain rule", &["Limits"]),
            atom("Product rule", &["Limits"]),
            atom("Limits", &[]),
        ];
        let l = layout(&atoms, &["Limits".into(), "Product rule".into()]);
        let col = |i: usize| l.nodes[i].column;
        assert_eq!((col(3), col(1), col(2), col(0)), (0, 1, 1, 2));
        assert_eq!((l.columns, l.rows), (3, 2));
        // The sequence puts Product rule above Chain rule.
        assert!(l.nodes[2].row < l.nodes[1].row);
        assert_eq!(l.edges.len(), 4);
    }

    #[test]
    fn assignments_sit_right_of_the_skills_they_test() {
        let mut data = LessonData { atoms: vec![atom("Limits", &[]), atom("Chain rule", &["Limits"])], ..Default::default() };
        let note = crate::assignment::tests::NOTE
            .replace("[\"[[Backward closures]]\", \"[[Topological sort]]\", \"[[MLP classes]]\"]", "[\"[[Chain rule]]\", \"[[Limits]]\"]");
        data.assignments.push(crate::assignment::Assignment::parse("Learning/L/Atoms/Assignments/Chain rule.md", &note).unwrap());
        let (items, layout) = lesson_graph(&data);
        assert_eq!(items, [GraphItem::Atom(0), GraphItem::Atom(1), GraphItem::Assignment(0)]);
        assert_eq!(layout.nodes[2].column, 2);
        assert!(layout.edges.contains(&(1, 2)) && layout.edges.contains(&(0, 2)) && layout.edges.contains(&(0, 1)));
    }

    #[test]
    fn cycles_and_unknown_names_are_tolerated() {
        let atoms = vec![atom("A", &["B", "Elsewhere"]), atom("B", &["A"]), atom("C", &["C"])];
        let l = layout(&atoms, &[]);
        assert_eq!(l.edges.len(), 2);
        assert!(l.columns <= 2);
        assert_eq!(l.nodes[2].column, 0);
    }
}
