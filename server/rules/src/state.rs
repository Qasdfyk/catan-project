//! The saved state, in the JSON shape of serializer.py, so a room saved by
//! either implementation loads in the other.
//!
//! `StateDoc` mirrors the JSON field by field and `serde` does the parsing;
//! `Game::from_doc` then turns names into indices and refuses what the rules
//! could never produce, so the rules never see a broken state.

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};

use crate::board::{Board, Port, Tile};
use crate::error::{Result, RuleError};
use crate::game::{Building, Game, Player, Settings, TradeOffer};
use crate::topology::{EDGE_COUNT, Hex, NODE_COUNT, TOPOLOGY};
use crate::types::{BuildingType, Color, DevCard, Hand, Phase, PortType, Resource, TRADABLE};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SettingsDoc {
    pub victory_points: i64,
    pub discard_limit: i64,
    pub desert: String,
    pub friendly_robber: bool,
    pub turn_seconds: Option<i64>,
}

impl Default for SettingsDoc {
    fn default() -> Self {
        Settings::default().into()
    }
}

impl From<Settings> for SettingsDoc {
    fn from(s: Settings) -> Self {
        SettingsDoc {
            victory_points: s.victory_points,
            discard_limit: s.discard_limit,
            desert: s.desert,
            friendly_robber: s.friendly_robber,
            turn_seconds: s.turn_seconds,
        }
    }
}

impl From<SettingsDoc> for Settings {
    fn from(s: SettingsDoc) -> Self {
        Settings {
            victory_points: s.victory_points,
            discard_limit: s.discard_limit,
            desert: s.desert,
            friendly_robber: s.friendly_robber,
            turn_seconds: s.turn_seconds,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CornerDoc {
    pub hex: Hex,
    pub direction: u8,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlayerDoc {
    #[serde(default)]
    pub id: String,
    pub name: String,
    pub color: Color,
    pub resources: IndexMap<Resource, i64>,
    pub victory_points: i64,
    #[serde(default)]
    pub dev_cards: Vec<DevCard>,
    #[serde(default)]
    pub new_dev_cards: Vec<DevCard>,
    #[serde(default)]
    pub knights_played: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OfferDoc {
    pub proposer: Color,
    pub give: IndexMap<Resource, i64>,
    pub get: IndexMap<Resource, i64>,
    pub accepted: Vec<Color>,
    pub declined: Vec<Color>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TileDoc {
    pub hex: Hex,
    pub resource: Resource,
    pub number: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PortDoc {
    #[serde(rename = "type")]
    pub kind: PortType,
    pub vertices: Vec<CornerDoc>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RoadDoc {
    pub hex: Hex,
    pub direction: u8,
    pub color: Color,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SettlementDoc {
    pub hex: Hex,
    pub direction: u8,
    pub owner: Color,
    #[serde(rename = "type")]
    pub kind: BuildingType,
}

fn main_phase() -> Phase {
    Phase::MainPhase
}

/// Keys missing from older saves take the defaults serializer.py gives them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StateDoc {
    pub players: Vec<PlayerDoc>,
    #[serde(default)]
    pub settings: Option<SettingsDoc>,
    pub current_turn_index: usize,
    #[serde(default)]
    pub turn_number: i64,
    pub turn_phase: Phase,
    #[serde(default)]
    pub dice_roll: Option<i64>,
    #[serde(default)]
    pub dice: Vec<i64>,
    #[serde(default)]
    pub roll_counts: Option<Vec<i64>>,

    #[serde(default)]
    pub setup_queue: Vec<usize>,
    #[serde(default)]
    pub setup_waiting_for_road: bool,
    #[serde(default)]
    pub setup_last_vertex: Option<CornerDoc>,

    #[serde(default)]
    pub pending_discards: IndexMap<Color, i64>,
    #[serde(default)]
    pub longest_road_holder: Option<Color>,
    #[serde(default)]
    pub road_lengths: IndexMap<Color, i64>,
    #[serde(default)]
    pub log: Vec<String>,

    #[serde(default)]
    pub trade_offer: Option<OfferDoc>,
    #[serde(default = "main_phase")]
    pub return_phase: Phase,
    #[serde(default)]
    pub free_roads_left: i64,
    #[serde(default)]
    pub dev_deck: Vec<DevCard>,
    #[serde(default)]
    pub dev_card_played: bool,
    #[serde(default)]
    pub largest_army_holder: Option<Color>,

    #[serde(default)]
    pub robber_hex: Option<Hex>,
    #[serde(default)]
    pub is_game_over: bool,
    #[serde(default)]
    pub winner_name: Option<String>,

    pub board_tiles: Vec<TileDoc>,
    pub ports: Vec<PortDoc>,
    pub roads: Vec<RoadDoc>,
    pub settlements: Vec<SettlementDoc>,
}

fn broken(what: String) -> RuleError {
    RuleError::Record(format!("Broken state: {what}"))
}

fn hand_from(map: &IndexMap<Resource, i64>) -> Result<Hand> {
    let mut hand = [0; 5];
    for (&r, &n) in map {
        match r.card() {
            Some(slot) => hand[slot] = n,
            None if n == 0 => {}
            None => return Err(broken("a hand holds desert cards".into())),
        }
    }
    Ok(hand)
}

/// Only the resources there are, as game.py writes an offer.
pub(crate) fn hand_map(hand: &Hand) -> IndexMap<Resource, i64> {
    TRADABLE.iter().zip(hand).filter(|&(_, &n)| n != 0).map(|(&r, &n)| (r, n)).collect()
}

fn node_of(c: &CornerDoc) -> Result<usize> {
    TOPOLOGY.node(c.hex, c.direction).ok_or_else(|| broken(format!("a corner off the board: {c:?}")))
}

fn corner_doc(c: crate::topology::Corner) -> CornerDoc {
    CornerDoc { hex: c.hex, direction: c.direction }
}

impl Game {
    pub fn from_json(json: &str) -> Result<Game> {
        let doc: StateDoc = serde_json::from_str(json).map_err(|e| broken(e.to_string()))?;
        Game::from_doc(doc)
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(&self.to_doc()).expect("a state always serializes")
    }

    pub fn from_doc(doc: StateDoc) -> Result<Game> {
        let tiles = doc.board_tiles.into_iter().map(|t| Tile { hex: t.hex, resource: t.resource, number: t.number }).collect();
        let ports = doc
            .ports
            .iter()
            .map(|p| Ok(Port { kind: p.kind, nodes: p.vertices.iter().map(node_of).collect::<Result<_>>()? }))
            .collect::<Result<_>>()?;
        let board = Board::new(tiles, ports)?;

        let players = doc
            .players
            .into_iter()
            .map(|p| {
                Ok(Player {
                    resources: hand_from(&p.resources)?,
                    name: p.name,
                    color: p.color,
                    id: p.id,
                    victory_points: p.victory_points,
                    dev_cards: p.dev_cards,
                    new_dev_cards: p.new_dev_cards,
                    knights_played: p.knights_played,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        let n = players.len();
        let has_color = |c: &Color| players.iter().any(|p| p.color == *c);
        if !(2..=4).contains(&n) || doc.current_turn_index >= n || doc.setup_queue.iter().any(|&s| s >= n) {
            return Err(broken("seats out of range".into()));
        }

        let mut roads = [None; EDGE_COUNT];
        let mut road_order = Vec::with_capacity(doc.roads.len());
        for r in &doc.roads {
            let e = TOPOLOGY.edge(r.hex, r.direction).ok_or_else(|| broken(format!("a road off the board: {r:?}")))?;
            if roads[e].replace(r.color).is_none() {
                road_order.push(e);
            }
        }
        let mut buildings = [None; NODE_COUNT];
        let mut building_order = Vec::with_capacity(doc.settlements.len());
        for s in &doc.settlements {
            let node = node_of(&CornerDoc { hex: s.hex, direction: s.direction })?;
            if buildings[node].replace(Building { owner: s.owner, kind: s.kind }).is_none() {
                building_order.push(node);
            }
        }
        let colors_known = road_order.iter().all(|&e| roads[e].as_ref().is_some_and(has_color))
            && building_order.iter().all(|&v| buildings[v].as_ref().is_some_and(|b: &Building| has_color(&b.owner)))
            && doc.pending_discards.keys().all(has_color)
            && doc.road_lengths.keys().all(has_color)
            && doc.longest_road_holder.iter().all(has_color)
            && doc.largest_army_holder.iter().all(has_color)
            && doc.trade_offer.iter().all(|o| has_color(&o.proposer) && o.accepted.iter().chain(&o.declined).all(has_color));
        if !colors_known {
            return Err(broken("a color nobody plays".into()));
        }
        if doc.robber_hex.is_some_and(|h| TOPOLOGY.hex(h).is_none()) {
            return Err(broken("the robber is off the board".into()));
        }

        let trade_offer = match doc.trade_offer {
            Some(o) => Some(TradeOffer {
                proposer: o.proposer,
                give: hand_from(&o.give)?,
                get: hand_from(&o.get)?,
                accepted: o.accepted,
                declined: o.declined,
            }),
            None => None,
        };
        let roll_counts = doc.roll_counts.filter(|c| !c.is_empty()).unwrap_or_else(|| vec![0; 11]);
        if roll_counts.len() != 11 {
            return Err(broken("roll counts need one entry per total".into()));
        }
        let winner = doc.winner_name.and_then(|name| players.iter().position(|p| p.name == name));

        Ok(Game {
            board,
            settings: doc.settings.unwrap_or_default().into(),
            current: doc.current_turn_index,
            turn_number: doc.turn_number,
            dice_roll: doc.dice_roll,
            dice: doc.dice,
            roll_counts,
            phase: doc.turn_phase,
            setup_queue: doc.setup_queue,
            setup_waiting_for_road: doc.setup_waiting_for_road,
            setup_last_vertex: doc.setup_last_vertex.as_ref().map(node_of).transpose()?,
            robber: doc.robber_hex,
            pending_discards: doc.pending_discards.into_iter().collect(),
            return_phase: doc.return_phase,
            free_roads_left: doc.free_roads_left,
            trade_offer,
            dev_deck: doc.dev_deck,
            dev_card_played: doc.dev_card_played,
            largest_army_holder: doc.largest_army_holder,
            longest_road_holder: doc.longest_road_holder,
            road_lengths: doc.road_lengths.into_iter().collect(),
            is_game_over: doc.is_game_over,
            winner,
            log: doc.log,
            roads,
            road_order,
            buildings,
            building_order,
            players,
            events: vec![],
            auto: false,
        })
    }

    pub fn to_doc(&self) -> StateDoc {
        StateDoc {
            players: self
                .players
                .iter()
                .map(|p| PlayerDoc {
                    id: p.id.clone(),
                    name: p.name.clone(),
                    color: p.color,
                    resources: TRADABLE.iter().zip(p.resources).map(|(&r, n)| (r, n)).collect(),
                    victory_points: p.victory_points,
                    dev_cards: p.dev_cards.clone(),
                    new_dev_cards: p.new_dev_cards.clone(),
                    knights_played: p.knights_played,
                })
                .collect(),
            settings: Some(self.settings.clone().into()),
            current_turn_index: self.current,
            turn_number: self.turn_number,
            turn_phase: self.phase,
            dice_roll: self.dice_roll,
            dice: self.dice.clone(),
            roll_counts: Some(self.roll_counts.clone()),
            setup_queue: self.setup_queue.clone(),
            setup_waiting_for_road: self.setup_waiting_for_road,
            setup_last_vertex: self.setup_last_vertex.map(|n| corner_doc(TOPOLOGY.nodes[n])),
            pending_discards: self.pending_discards.iter().copied().collect(),
            longest_road_holder: self.longest_road_holder,
            road_lengths: self.road_lengths.iter().copied().collect(),
            log: self.log.clone(),
            trade_offer: self.trade_offer.as_ref().map(|o| OfferDoc {
                proposer: o.proposer,
                give: hand_map(&o.give),
                get: hand_map(&o.get),
                accepted: o.accepted.clone(),
                declined: o.declined.clone(),
            }),
            return_phase: self.return_phase,
            free_roads_left: self.free_roads_left,
            dev_deck: self.dev_deck.clone(),
            dev_card_played: self.dev_card_played,
            largest_army_holder: self.largest_army_holder,
            robber_hex: self.robber,
            is_game_over: self.is_game_over,
            winner_name: self.winner.map(|w| self.players[w].name.clone()),
            board_tiles: self.board.tiles.iter().map(|t| TileDoc { hex: t.hex, resource: t.resource, number: t.number }).collect(),
            ports: self
                .board
                .ports
                .iter()
                .map(|p| PortDoc { kind: p.kind, vertices: p.nodes.iter().map(|&n| corner_doc(TOPOLOGY.nodes[n])).collect() })
                .collect(),
            roads: self
                .road_order
                .iter()
                .map(|&e| RoadDoc {
                    hex: TOPOLOGY.edges[e].hex,
                    direction: TOPOLOGY.edges[e].direction,
                    color: self.roads[e].expect("listed roads exist"),
                })
                .collect(),
            settlements: self
                .building_order
                .iter()
                .map(|&n| {
                    let b = self.buildings[n].expect("listed buildings exist");
                    SettlementDoc { hex: TOPOLOGY.nodes[n].hex, direction: TOPOLOGY.nodes[n].direction, owner: b.owner, kind: b.kind }
                })
                .collect(),
        }
    }
}
