//! The shape of the board: 19 hexes, 54 corners and 72 sides, numbered once.
//!
//! game.py names a corner by any hex that touches it plus a direction, and
//! hashes those names on every lookup (cProfile: 5 million `get_canonical`
//! calls in 3,700 actions). Here every corner and side gets a small index the
//! first time the topology is used, and the rules work with indices and
//! fixed tables. The canonical name of each one is still the one game.py
//! picks, because the JSON state and the game records spell positions that way.

use std::collections::HashMap;
use std::sync::LazyLock;

use serde::{Deserialize, Serialize};

/// Cube coordinates of a hex: q + r + s = 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Hex {
    pub q: i64,
    pub r: i64,
    pub s: i64,
}

/// Pointy top, clockwise from East, as in hex_lib.py.
const DIRECTIONS: [(i64, i64, i64); 6] = [(1, 0, -1), (0, 1, -1), (-1, 1, 0), (-1, 0, 1), (0, -1, 1), (1, -1, 0)];

impl Hex {
    pub const fn new(q: i64, r: i64, s: i64) -> Self {
        Hex { q, r, s }
    }

    pub fn neighbor(self, direction: u8) -> Hex {
        let (dq, dr, ds) = DIRECTIONS[usize::from(direction % 6)];
        Hex::new(self.q + dq, self.r + dr, self.s + ds)
    }

    fn key(self) -> (i64, i64, i64) {
        (self.q, self.r, self.s)
    }
}

/// A corner or a side, named the way game.py names it: a hex and a direction.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Corner {
    pub hex: Hex,
    pub direction: u8,
}

/// For corner d of a hex, the two other hexes that share it and the corner's number on each.
const SAME_VERTEX: [[(u8, u8); 2]; 6] =
    [[(5, 2), (0, 4)], [(0, 3), (1, 5)], [(1, 4), (2, 0)], [(2, 5), (3, 1)], [(3, 0), (4, 2)], [(4, 1), (5, 3)]];
/// For corner d, the side that leaves it outward: (neighbor direction, side on that neighbor).
const SPOKE: [(u8, u8); 6] = [(5, 1), (0, 2), (1, 3), (2, 4), (3, 5), (4, 0)];

/// Of the three names of a corner, the one whose hex is smallest by (q, r, s).
pub fn canonical_vertex(hex: Hex, direction: u8) -> Corner {
    let d = direction % 6;
    let mut best = Corner { hex, direction: d };
    for (towards, index) in SAME_VERTEX[usize::from(d)] {
        let other = Corner { hex: hex.neighbor(towards), direction: index };
        if other.hex.key() < best.hex.key() {
            best = other;
        }
    }
    best
}

/// Of the two names of a side, the one whose hex is smaller by (q, r, s).
pub fn canonical_edge(hex: Hex, direction: u8) -> Corner {
    let d = direction % 6;
    let other = Corner { hex: hex.neighbor(d), direction: (d + 3) % 6 };
    if hex.key() < other.hex.key() { Corner { hex, direction: d } } else { other }
}

/// The two corners at the ends of a side, in game.py's order.
pub fn edge_vertices(edge: Corner) -> [Corner; 2] {
    [canonical_vertex(edge.hex, edge.direction), canonical_vertex(edge.hex, (edge.direction + 1) % 6)]
}

/// The three sides meeting at a corner, in game.py's order (some may be off the board).
pub fn vertex_edges(vertex: Corner) -> [Corner; 3] {
    let (towards, side) = SPOKE[usize::from(vertex.direction)];
    [
        canonical_edge(vertex.hex, vertex.direction),
        canonical_edge(vertex.hex, (vertex.direction + 5) % 6),
        canonical_edge(vertex.hex.neighbor(towards), side),
    ]
}

/// The three hexes meeting at a corner, in game.py's order (some may be off the board).
pub fn vertex_hexes(vertex: Corner) -> [Hex; 3] {
    [vertex.hex, vertex.hex.neighbor(vertex.direction), vertex.hex.neighbor((vertex.direction + 5) % 6)]
}

pub const HEX_COUNT: usize = 19;
pub const NODE_COUNT: usize = 54;
pub const EDGE_COUNT: usize = 72;
pub const RADIUS: i64 = 2;

pub struct Topology {
    /// In the order Board._generate_hex_grid makes them.
    pub hexes: Vec<Hex>,
    /// Canonical names, sorted by (q, r, s, direction).
    pub nodes: Vec<Corner>,
    pub edges: Vec<Corner>,
    /// The sides of each corner that are on the board.
    pub node_edges: Vec<Vec<usize>>,
    /// The corners one side away.
    pub node_neighbors: Vec<Vec<usize>>,
    /// The hexes touching each corner, in game.py's order, with their index if on the board.
    pub node_hexes: Vec<[(Hex, Option<usize>); 3]>,
    pub edge_nodes: Vec<[usize; 2]>,
    /// Corner d of each hex, for d from 0 to 5.
    pub hex_nodes: Vec<[usize; 6]>,
    /// Every name a client can use, answered by one array read: (q, r, direction) within
    /// three hexes of the center, which is as far as a name of a board corner can be.
    node_at: Vec<Option<usize>>,
    edge_at: Vec<Option<usize>>,
    hex_at: Vec<Option<usize>>,
}

const SPAN: i64 = 2 * (RADIUS + 1) + 1;

/// The slot of a name in the lookup tables, if it is near enough to name anything.
fn slot(hex: Hex, direction: u8) -> Option<usize> {
    let near = |x: i64| x.abs() <= RADIUS + 1;
    if !(near(hex.q) && near(hex.r) && near(hex.s)) {
        return None;
    }
    let cell = (hex.q + RADIUS + 1) * SPAN + hex.r + RADIUS + 1;
    Some(cell as usize * 6 + usize::from(direction % 6))
}

pub static TOPOLOGY: LazyLock<Topology> = LazyLock::new(Topology::build);

impl Topology {
    fn build() -> Topology {
        let mut hexes = Vec::with_capacity(HEX_COUNT);
        for q in -RADIUS..=RADIUS {
            for r in (-RADIUS).max(-q - RADIUS)..=RADIUS.min(-q + RADIUS) {
                hexes.push(Hex::new(q, r, -q - r));
            }
        }

        let sorted = |mut v: Vec<Corner>| {
            v.sort_by_key(|c| (c.hex.key(), c.direction));
            v.dedup();
            v
        };
        let nodes = sorted(hexes.iter().flat_map(|&h| (0..6).map(move |d| canonical_vertex(h, d))).collect());
        let edges = sorted(hexes.iter().flat_map(|&h| (0..6).map(move |d| canonical_edge(h, d))).collect());
        let node_index: HashMap<Corner, usize> = nodes.iter().enumerate().map(|(i, &c)| (c, i)).collect();
        let edge_index: HashMap<Corner, usize> = edges.iter().enumerate().map(|(i, &c)| (c, i)).collect();
        let hex_index = |h: Hex| hexes.iter().position(|&x| x == h);

        let edge_nodes: Vec<[usize; 2]> = edges.iter().map(|&e| edge_vertices(e).map(|v| node_index[&v])).collect();
        let node_edges: Vec<Vec<usize>> =
            nodes.iter().map(|&v| vertex_edges(v).iter().filter_map(|e| edge_index.get(e).copied()).collect()).collect();
        let node_neighbors = (0..nodes.len())
            .map(|n| node_edges[n].iter().map(|&e| if edge_nodes[e][0] == n { edge_nodes[e][1] } else { edge_nodes[e][0] }).collect())
            .collect();
        let node_hexes = nodes.iter().map(|&v| vertex_hexes(v).map(|h| (h, hex_index(h)))).collect();
        let hex_nodes = hexes.iter().map(|&h| std::array::from_fn(|d| node_index[&canonical_vertex(h, d as u8)])).collect();

        let mut node_at = vec![None; (SPAN * SPAN * 6) as usize];
        let mut edge_at = node_at.clone();
        let mut hex_at = node_at.clone();
        let reach = RADIUS + 1;
        for q in -reach..=reach {
            for r in -reach..=reach {
                let hex = Hex::new(q, r, -q - r);
                for d in 0..6 {
                    if let Some(at) = slot(hex, d) {
                        node_at[at] = node_index.get(&canonical_vertex(hex, d)).copied();
                        edge_at[at] = edge_index.get(&canonical_edge(hex, d)).copied();
                        hex_at[at] = hex_index(hex);
                    }
                }
            }
        }
        let topology =
            Topology { hexes, nodes, edges, node_edges, node_neighbors, node_hexes, edge_nodes, hex_nodes, node_at, edge_at, hex_at };
        assert_eq!((topology.hexes.len(), topology.nodes.len(), topology.edges.len()), (HEX_COUNT, NODE_COUNT, EDGE_COUNT));
        topology
    }

    /// The index of a corner given by any of its names, or None when it is off the board.
    pub fn node(&self, hex: Hex, direction: u8) -> Option<usize> {
        slot(hex, direction).and_then(|at| self.node_at[at])
    }

    pub fn edge(&self, hex: Hex, direction: u8) -> Option<usize> {
        slot(hex, direction).and_then(|at| self.edge_at[at])
    }

    pub fn hex(&self, hex: Hex) -> Option<usize> {
        slot(hex, 0).and_then(|at| self.hex_at[at])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_and_neighbors() {
        let t = &*TOPOLOGY;
        assert_eq!(t.hexes[9], Hex::new(0, 0, 0), "the center is where game.py puts a centered desert");
        // Every side has two ends, every corner two or three sides
        assert!(t.node_edges.iter().all(|e| (2..=3).contains(&e.len())));
        assert_eq!(t.node_edges.iter().map(Vec::len).sum::<usize>(), 2 * EDGE_COUNT);
        // 30 corners on the coast touch one or two hexes, 24 inside touch three
        let inner = t.node_hexes.iter().filter(|h| h.iter().all(|(_, i)| i.is_some())).count();
        assert_eq!(inner, 24);
    }

    #[test]
    fn every_name_of_a_corner_finds_the_same_index() {
        let t = &*TOPOLOGY;
        for (n, &v) in t.nodes.iter().enumerate() {
            for (h, _) in t.node_hexes[n] {
                let named: Vec<_> = (0..6).filter(|&d| canonical_vertex(h, d) == v).collect();
                assert_eq!(named.len(), 1, "each hex touching a corner names it once");
                assert_eq!(t.node(h, named[0]), Some(n));
            }
        }
        assert_eq!(t.node(Hex::new(5, -5, 0), 0), None);
        assert_eq!(t.edge(Hex::new(i64::MAX, 0, -i64::MAX), 0), None);
    }
}
