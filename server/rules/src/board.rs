//! Tiles, numbers and ports, and how a new board is dealt (board.py).

use rand::Rng;
use rand::seq::SliceRandom;

use crate::error::{Result, RuleError};
use crate::topology::{EDGE_COUNT, HEX_COUNT, Hex, TOPOLOGY};
use crate::types::{PortType, Resource};

#[derive(Debug, Clone, PartialEq)]
pub struct Tile {
    pub hex: Hex,
    pub resource: Resource,
    /// None on the desert.
    pub number: Option<i64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Port {
    pub kind: PortType,
    /// The two corners that use it.
    pub nodes: Vec<usize>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Board {
    /// In the order of the saved state, which is the order game.py pays out in.
    pub tiles: Vec<Tile>,
    pub ports: Vec<Port>,
    /// For each hex of the topology, its tile in `tiles`.
    tile_at: [usize; HEX_COUNT],
}

pub const DESERT_RANDOM: &str = "random";
pub const DESERT_CENTER: &str = "center";
const RED_NUMBERS: [i64; 2] = [6, 8];

impl Board {
    /// A board from saved tiles. It must cover exactly the 19 hexes of the standard island.
    pub fn new(tiles: Vec<Tile>, ports: Vec<Port>) -> Result<Board> {
        let mut tile_at = [usize::MAX; HEX_COUNT];
        for (i, tile) in tiles.iter().enumerate() {
            let at = TOPOLOGY.hex(tile.hex).ok_or_else(|| RuleError::Record(format!("A tile off the island: {:?}.", tile.hex)))?;
            if tile_at[at] != usize::MAX {
                return Err(RuleError::Record(format!("Two tiles on {:?}.", tile.hex)));
            }
            tile_at[at] = i;
        }
        if tiles.len() != HEX_COUNT {
            return Err(RuleError::Record(format!("The island needs {HEX_COUNT} tiles, not {}.", tiles.len())));
        }
        Ok(Board { tiles, ports, tile_at })
    }

    /// The tile on hex `at` of the topology.
    pub fn tile(&self, at: usize) -> &Tile {
        &self.tiles[self.tile_at[at]]
    }

    pub fn tile_on(&self, hex: Hex) -> Option<&Tile> {
        TOPOLOGY.hex(hex).map(|at| self.tile(at))
    }

    /// A new random board: shuffled until no 6 or 8 touches another (Board.create_standard_game).
    pub fn standard(desert: &str, rng: &mut impl Rng) -> Result<Board> {
        if desert != DESERT_RANDOM && desert != DESERT_CENTER {
            return Err(RuleError::Record(format!("Unknown desert placement: {desert}.")));
        }
        use Resource::*;
        let mut resources = [[Wood; 4].as_slice(), &[Sheep; 4], &[Wheat; 4], &[Brick; 3], &[Ore; 3], &[Desert]].concat();
        let mut numbers = vec![2, 3, 3, 4, 4, 5, 5, 6, 6, 8, 8, 9, 9, 10, 10, 11, 11, 12];
        let hexes = &TOPOLOGY.hexes;
        loop {
            resources.shuffle(rng);
            if desert == DESERT_CENTER {
                let at = resources.iter().position(|&r| r == Desert).expect("one desert");
                resources.remove(at);
                resources.insert(9, Desert);
            }
            numbers.shuffle(rng);
            let mut next = numbers.iter();
            let tiles = hexes
                .iter()
                .zip(&resources)
                .map(|(&hex, &resource)| Tile { hex, resource, number: if resource == Desert { None } else { next.next().copied() } })
                .collect();
            let board = Board::new(tiles, Vec::new())?;
            if !board.red_numbers_touch() {
                let mut kinds = [
                    [PortType::Generic; 4].as_slice(),
                    &[PortType::Wood, PortType::Brick, PortType::Sheep, PortType::Wheat, PortType::Ore],
                ]
                .concat();
                kinds.shuffle(rng);
                let ports = port_slots().into_iter().zip(kinds).map(|(nodes, kind)| Port { kind, nodes: nodes.to_vec() }).collect();
                return Ok(Board { ports, ..board });
            }
        }
    }

    fn red_numbers_touch(&self) -> bool {
        self.tiles
            .iter()
            .filter(|t| t.number.is_some_and(|n| RED_NUMBERS.contains(&n)))
            .any(|t| (0..6).any(|d| self.tile_on(t.hex.neighbor(d)).is_some_and(|n| n.number.is_some_and(|n| RED_NUMBERS.contains(&n)))))
    }
}

/// The corners of the 9 port slots. Walking the 30 coastal sides from the
/// first one, ports sit every 3, 3 and 4 sides, the gaps of the printed
/// frame. Only which port goes where is random, so the slots are fixed.
pub fn port_slots() -> Vec<[usize; 2]> {
    let t = &*TOPOLOGY;
    let touches = |e: usize| {
        let edge = t.edges[e];
        [edge.hex, edge.hex.neighbor(edge.direction)].iter().filter(|&&h| t.hex(h).is_some()).count()
    };
    let mut remaining: Vec<bool> = (0..EDGE_COUNT).map(|e| touches(e) == 1).collect();
    let first = (0..EDGE_COUNT)
        .filter(|&e| remaining[e])
        .min_by_key(|&e| (t.edges[e].hex.q, t.edges[e].hex.r, t.edges[e].direction))
        .expect("the island has a coast");

    let mut walk = vec![first];
    remaining[first] = false;
    let mut vertex = t.edge_nodes[first][1];
    while let Some(&next) = t.node_edges[vertex].iter().find(|&&e| remaining[e]) {
        remaining[next] = false;
        walk.push(next);
        let [a, b] = t.edge_nodes[next];
        vertex = if a == vertex { b } else { a };
    }
    assert_eq!(walk.len(), 30, "the coast is one closed walk");

    let mut slots = Vec::new();
    let mut index = 0;
    for i in 0..9 {
        slots.push(t.edge_nodes[walk[index]]);
        index += if i % 3 == 2 { 4 } else { 3 };
    }
    slots
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::SeedableRng;
    use rand::rngs::StdRng;

    #[test]
    fn a_dealt_board_is_standard() {
        let mut rng = StdRng::seed_from_u64(1);
        for desert in [DESERT_RANDOM, DESERT_CENTER] {
            for _ in 0..50 {
                let board = Board::standard(desert, &mut rng).unwrap();
                assert!(!board.red_numbers_touch());
                assert_eq!(board.tiles.iter().filter(|t| t.number.is_none()).count(), 1);
                assert_eq!(board.ports.len(), 9);
                assert_eq!(board.ports.iter().filter(|p| p.kind == PortType::Generic).count(), 4);
                if desert == DESERT_CENTER {
                    assert_eq!(board.tile_on(Hex::new(0, 0, 0)).unwrap().resource, Resource::Desert);
                }
            }
        }
        assert!(Board::standard("left", &mut rng).is_err());
    }
}
