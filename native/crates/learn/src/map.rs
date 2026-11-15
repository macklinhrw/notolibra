//! The atom map (November 4, 2026): every lesson's atoms as one graph, so
//! a lesson's graph is the map seen through one lesson, and the whole vault
//! is the same map with every lesson in it.
//!
//! - **Skills** are the map's places: placed by depth (right of everything
//!   they require in their own lesson) and row ([`crate::graph::layout_items`]
//!   over the lesson's skills alone, in its sequence).
//! - **Moons:** a memory and a quiz on one skill aren't places of their
//!   own: each orbits its skill ([`MapNode::parent`]), so the map draws no
//!   line for it. Memories are listed before quizzes, each in the lesson's order.
//! - **Card moons** (docs/learn-language-courses.md, section 4): a deck's
//!   cards are never moons one by one. A skill's cards (the first skill of
//!   the lesson they require) are one moon of that skill
//!   ([`MapKind::Cards`], keyed as `LessonData::card_groups` keys them); a
//!   deck's cards that wait for no skill are one moon of the skill that
//!   teaches the deck's first card (`LessonData::card_home`, from its
//!   `taught_in`), else one node of their own above the lesson's first column. The map's view opens a small group into its
//!   cards when it is focused and zoomed in.
//! - **Hubs:** an assignment, and a test of several skills (a placement, a
//!   re-check), sit right of the deepest skill they test, joined to each
//!   by a [`EdgeKind::Tests`] edge the map shows only when one end is in focus.
//! - **Edges between skills** are kept only where no longer chain already
//!   says the same (the transitive reduction), so the lines that remain are
//!   the ones that add something. `requires` naming a skill of another
//!   lesson makes an [`EdgeKind::Across`] edge.

use crate::atom::Kind;
use crate::cards::GroupKey;
use crate::graph::GraphItem;
use crate::library::LessonData;
use crate::props::same_name;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MapKind {
    Skill,
    Memory,
    Test,
    Assignment,
    /// A skill's or a deck's cards, as one node ([`MapNode::group`]).
    Cards,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EdgeKind {
    /// A skill requires another of its lesson.
    Requires,
    /// A skill requires a skill of another lesson.
    Across,
    /// A hub (an assignment, a test of several skills) tests a skill.
    Tests,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MapNode {
    /// Its lesson, as an index into the lessons given to [`build`].
    pub lesson: usize,
    pub item: GraphItem,
    pub kind: MapKind,
    /// The skill a moon orbits (a node index).
    pub parent: Option<usize>,
    /// Its column in its lesson (a moon's is its skill's).
    pub depth: usize,
    /// Its row in its column (a hub's is the mean of what it tests).
    pub row: f32,
    /// A card group's key ([`MapKind::Cards`]); its `item` is the group's first card review.
    pub group: Option<GroupKey>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Map {
    pub nodes: Vec<MapNode>,
    /// `(from, to, kind)`: `to` requires or tests `from`.
    pub edges: Vec<(usize, usize, EdgeKind)>,
    /// Each lesson's columns and its tallest column's skills.
    pub extents: Vec<(usize, usize)>,
}

impl Map {
    /// The moons orbiting node `i`, in order.
    pub fn moons(&self, i: usize) -> impl Iterator<Item = usize> + '_ {
        self.nodes.iter().enumerate().filter(move |(_, n)| n.parent == Some(i)).map(|(j, _)| j)
    }
}

/// The map of `lessons`, in their order.
pub fn build(lessons: &[&LessonData]) -> Map {
    let mut nodes: Vec<MapNode> = Vec::new();
    let mut extents = Vec::new();
    // Each lesson's atoms, tests and assignments as node indices.
    let mut atom_node: Vec<Vec<usize>> = Vec::new();
    for (li, data) in lessons.iter().enumerate() {
        let skills: Vec<usize> = (0..data.atoms.len()).filter(|&i| data.atoms[i].kind == Kind::Skill).collect();
        let items: Vec<(String, Vec<String>)> = skills
            .iter()
            .map(|&i| {
                let a = &data.atoms[i];
                (
                    a.title.clone(),
                    a.requires.iter().filter(|r| data.atom_named(r).is_some_and(|j| data.atoms[j].kind == Kind::Skill)).cloned().collect(),
                )
            })
            .collect();
        let sequence: Vec<String> = data.lesson.sequence.clone();
        let layout = crate::graph::layout_items(&items, &sequence);
        extents.push((layout.columns.max(1), layout.rows.max(1)));
        let mut here = vec![usize::MAX; data.atoms.len()];
        for (k, &i) in skills.iter().enumerate() {
            here[i] = nodes.len();
            let place = layout.nodes[k];
            nodes.push(MapNode {
                lesson: li,
                item: GraphItem::Atom(i),
                kind: MapKind::Skill,
                parent: None,
                depth: place.column,
                row: place.row as f32,
                group: None,
            });
        }
        atom_node.push(here);
    }
    let order = |li: usize, name: &str| lessons[li].lesson.sequence.iter().position(|s| same_name(s, name)).unwrap_or(usize::MAX);
    // A skill of lesson `li` named `name`, else of another lesson.
    let skill_named = |li: usize, name: &str, nodes_of: &Vec<Vec<usize>>| -> Option<usize> {
        let find = |l: usize| lessons[l].atom_named(name).filter(|&j| lessons[l].atoms[j].kind == Kind::Skill).map(|j| nodes_of[l][j]);
        find(li).or_else(|| (0..lessons.len()).filter(|&l| l != li).find_map(find))
    };
    let mut edges: Vec<(usize, usize, EdgeKind)> = Vec::new();
    let mut requires: Vec<Vec<usize>> = vec![Vec::new(); nodes.len()];
    for (li, data) in lessons.iter().enumerate() {
        for (i, atom) in data.atoms.iter().enumerate() {
            if atom.kind != Kind::Skill {
                continue;
            }
            let to = atom_node[li][i];
            for name in &atom.requires {
                if let Some(from) = skill_named(li, name, &atom_node).filter(|&f| f != to) {
                    requires[to].push(from);
                }
            }
            requires[to].sort_unstable();
            requires[to].dedup();
        }
    }
    // Ancestors, for the transitive reduction (a cycle adds none of its own).
    let n = nodes.len();
    let mut ancestors: Vec<Option<Vec<bool>>> = vec![None; n];
    fn reach(i: usize, requires: &[Vec<usize>], ancestors: &mut Vec<Option<Vec<bool>>>, visiting: &mut Vec<bool>) -> Vec<bool> {
        if let Some(a) = &ancestors[i] {
            return a.clone();
        }
        visiting[i] = true;
        let mut out = vec![false; requires.len()];
        for &r in &requires[i] {
            if visiting[r] {
                continue;
            }
            out[r] = true;
            for (k, &yes) in reach(r, requires, ancestors, visiting).iter().enumerate() {
                out[k] |= yes;
            }
        }
        visiting[i] = false;
        ancestors[i] = Some(out.clone());
        out
    }
    let mut visiting = vec![false; n];
    let reached: Vec<Vec<bool>> = (0..n).map(|i| reach(i, &requires, &mut ancestors, &mut visiting)).collect();
    for to in 0..n {
        for &from in &requires[to] {
            let implied = requires[to].iter().any(|&other| other != from && reached[other][from] && !reached[from][other]);
            if !implied {
                let kind = if nodes[from].lesson == nodes[to].lesson { EdgeKind::Requires } else { EdgeKind::Across };
                edges.push((from, to, kind));
            }
        }
    }
    // Moons and hubs.
    for (li, data) in lessons.iter().enumerate() {
        let skill_in_lesson = |name: &str| data.atom_named(name).filter(|&j| data.atoms[j].kind == Kind::Skill).map(|j| atom_node[li][j]);
        let mut moons: Vec<(usize, usize, usize, MapNode)> = Vec::new();
        let mut groups: std::collections::HashSet<GroupKey> = std::collections::HashSet::new();
        let mut free = 0;
        for (i, atom) in data.atoms.iter().enumerate() {
            if atom.kind == Kind::Skill {
                continue;
            }
            // A card joins its skill's (or its deck's) one node.
            if let Some(card) = &atom.card {
                if card.joined {
                    continue;
                }
                let skill = data.skills_of_memory(i).first().copied();
                let key = skill.map_or_else(|| GroupKey::Deck(card.deck.clone()), GroupKey::Skill);
                if groups.contains(&key) {
                    continue;
                }
                // A deck that waits for no skill orbits the skill that teaches its first card.
                let home = skill.or_else(|| data.card_home(i));
                let parent = home.map(|s| atom_node[li][s]).filter(|&p| p != usize::MAX);
                let (depth, row) = match parent {
                    Some(p) => (nodes[p].depth, nodes[p].row),
                    None => {
                        free += 1;
                        (0, -0.4 - free as f32 * 0.6)
                    }
                };
                groups.insert(key.clone());
                moons.push((
                    0,
                    usize::MAX - 1,
                    i,
                    MapNode { lesson: li, item: GraphItem::Atom(i), kind: MapKind::Cards, parent, depth, row, group: Some(key) },
                ));
                continue;
            }
            let parent = atom.requires.iter().find_map(|r| skill_in_lesson(r));
            let (depth, row) = parent.map_or((0, 0.), |p| (nodes[p].depth, nodes[p].row));
            moons.push((
                0,
                order(li, &atom.title),
                i,
                MapNode { lesson: li, item: GraphItem::Atom(i), kind: MapKind::Memory, parent, depth, row, group: None },
            ));
        }
        let mut hubs: Vec<(MapNode, Vec<usize>)> = Vec::new();
        for (ti, test) in data.tests.iter().enumerate() {
            let tested: Vec<usize> = dedup(test.tests.iter().filter_map(|s| skill_in_lesson(s)).collect());
            if tested.len() == 1 {
                let p = tested[0];
                moons.push((
                    1,
                    usize::MAX,
                    ti,
                    MapNode {
                        lesson: li,
                        item: GraphItem::Test(ti),
                        kind: MapKind::Test,
                        parent: Some(p),
                        depth: nodes[p].depth,
                        row: nodes[p].row,
                        group: None,
                    },
                ));
            } else {
                hubs.push((hub(li, GraphItem::Test(ti), MapKind::Test, &tested, &nodes), tested));
            }
        }
        for (ai, a) in data.assignments.iter().enumerate() {
            let tested: Vec<usize> = dedup(a.tests.iter().filter_map(|s| skill_in_lesson(s)).collect());
            hubs.push((hub(li, GraphItem::Assignment(ai), MapKind::Assignment, &tested, &nodes), tested));
        }
        moons.sort_by_key(|m| (m.0, m.1, m.2));
        for (_, _, _, moon) in moons {
            nodes.push(moon);
        }
        for (node, tested) in hubs {
            let at = nodes.len();
            nodes.push(node);
            edges.extend(tested.into_iter().map(|s| (s, at, EdgeKind::Tests)));
        }
    }
    Map { nodes, edges, extents }
}

fn dedup(mut v: Vec<usize>) -> Vec<usize> {
    v.sort_unstable();
    v.dedup();
    v
}

/// A hub right of the deepest skill it tests, at their mean row.
fn hub(lesson: usize, item: GraphItem, kind: MapKind, tested: &[usize], nodes: &[MapNode]) -> MapNode {
    let depth = tested.iter().map(|&s| nodes[s].depth + 1).max().unwrap_or(0);
    let row = if tested.is_empty() { 0. } else { tested.iter().map(|&s| nodes[s].row).sum::<f32>() / tested.len() as f32 };
    MapNode { lesson, item, kind, parent: None, depth, row, group: None }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::atom::{Atom, new_note};

    fn atom(lesson: &str, kind: Kind, title: &str, requires: &[&str]) -> Atom {
        let requires: Vec<String> = requires.iter().map(|r| r.to_string()).collect();
        Atom::parse(&format!("Learning/{lesson}/{title}.md"), &new_note(kind, title, lesson, &requires, None)).unwrap()
    }

    fn lesson(name: &str, atoms: Vec<Atom>) -> LessonData {
        let mut data = LessonData { atoms, ..Default::default() };
        data.lesson.title = name.to_owned();
        data
    }

    #[test]
    fn memories_orbit_their_skill_and_implied_edges_go() {
        let data = lesson(
            "L",
            vec![
                atom("L", Kind::Skill, "Limits", &[]),
                atom("L", Kind::Skill, "Derivatives", &["Limits"]),
                // Limits is implied by Derivatives: no edge of its own.
                atom("L", Kind::Skill, "Chain rule", &["Derivatives", "Limits"]),
                atom("L", Kind::Memory, "Definition of a limit", &["Limits"]),
            ],
        );
        let map = build(&[&data]);
        let skill = |t: &str| map.nodes.iter().position(|n| n.item == GraphItem::Atom(data.atom_named(t).unwrap())).unwrap();
        let (limits, derivatives, chain, memory) =
            (skill("Limits"), skill("Derivatives"), skill("Chain rule"), skill("Definition of a limit"));
        assert_eq!(map.nodes[memory].parent, Some(limits));
        assert_eq!(map.nodes[memory].kind, MapKind::Memory);
        assert_eq!(map.edges, vec![(limits, derivatives, EdgeKind::Requires), (derivatives, chain, EdgeKind::Requires)]);
        assert_eq!((map.nodes[limits].depth, map.nodes[chain].depth), (0, 2));
        assert_eq!(map.moons(limits).collect::<Vec<_>>(), vec![memory]);
        assert_eq!(map.extents, vec![(3, 1)]);
    }

    #[test]
    fn a_skill_of_another_lesson_makes_an_edge_across() {
        let probability = lesson("P", vec![atom("P", Kind::Skill, "Normalise weights into a PMF", &[])]);
        let makemore = lesson("M", vec![atom("M", Kind::Skill, "Estimate n-gram probabilities", &["Normalise weights into a PMF"])]);
        let map = build(&[&makemore, &probability]);
        assert_eq!(map.edges, vec![(1, 0, EdgeKind::Across)]);
        // Depth counts only the lesson's own skills.
        assert_eq!(map.nodes[0].depth, 0);
    }

    #[test]
    fn cycles_are_tolerated() {
        let data = lesson("L", vec![atom("L", Kind::Skill, "A", &["B"]), atom("L", Kind::Skill, "B", &["A"])]);
        let map = build(&[&data]);
        assert_eq!(map.edges.len(), 2);
    }
}
