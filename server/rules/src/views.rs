//! What each player may see (views.py): the public part goes to the whole
//! room, the private part with hands and legal moves only to its seat. The
//! room's own fields (names of bots, timer, version) are the server's to add.
//!
//! Each view is a struct that serde writes straight to JSON text. A first
//! version built a `serde_json::Value` tree and copied fields out of it: the
//! public view alone took 200 us an action, 60% of the whole pipeline.

use indexmap::IndexMap;
use serde::Serialize;

use crate::game::Game;
use crate::state::{CornerDoc, PortDoc, RoadDoc, SettlementDoc, TileDoc, hand_map};
use crate::topology::{Corner, Hex, TOPOLOGY};
use crate::types::{Color, DevCard, Phase, Resource, TRADABLE};

#[derive(Debug, Serialize)]
pub struct PublicView {
    pub players: Vec<PublicPlayer>,
    pub game: PublicGame,
}

#[derive(Debug, Serialize)]
pub struct PublicPlayer {
    pub seat: usize,
    pub name: String,
    pub color: Color,
    /// Hidden cards are revealed when they can no longer be used against the owner.
    pub victory_points: i64,
    pub card_count: i64,
    pub road_length: i64,
    pub pending_discard: i64,
    pub dev_card_count: usize,
    pub knights_played: i64,
}

#[derive(Debug, Serialize)]
pub struct PublicGame {
    pub turn_phase: Phase,
    pub dice_roll: Option<i64>,
    pub dice: Vec<i64>,
    pub setup_waiting_for_road: bool,
    pub robber_hex: Option<Hex>,
    pub is_game_over: bool,
    pub board_tiles: Vec<TileDoc>,
    pub ports: Vec<PortDoc>,
    pub roads: Vec<RoadDoc>,
    pub settlements: Vec<SettlementDoc>,
    pub longest_road_holder: Option<Color>,
    pub largest_army_holder: Option<Color>,
    pub free_roads_left: i64,
    pub log: Vec<String>,
    pub roll_counts: Vec<i64>,
    pub current_seat: usize,
    pub winner_seat: Option<usize>,
    pub bank: IndexMap<Resource, i64>,
    pub dev_deck_count: usize,
    pub trade_offer: Option<PublicOffer>,
}

#[derive(Debug, Serialize)]
pub struct PublicOffer {
    pub proposer_seat: usize,
    pub give: IndexMap<Resource, i64>,
    pub get: IndexMap<Resource, i64>,
    pub accepted_seats: Vec<usize>,
    pub declined_seats: Vec<usize>,
}

#[derive(Debug, Serialize)]
pub struct PrivateView {
    pub seat: usize,
    pub resources: IndexMap<Resource, i64>,
    pub trade_rates: IndexMap<Resource, i64>,
    pub dev_cards: Vec<DevCard>,
    pub hidden_points: i64,
    pub legal: Legal,
}

/// The moves a seat may make now, so the board highlights and the bots read the same list.
#[derive(Debug, Serialize)]
pub struct Legal {
    pub settlements: Vec<CornerDoc>,
    pub roads: Vec<CornerDoc>,
    pub cities: Vec<CornerDoc>,
    pub robber_hexes: Vec<Hex>,
    pub steal_targets: Vec<usize>,
    pub must_discard: i64,
    pub can_buy_dev_card: bool,
    pub playable_dev_cards: Vec<DevCard>,
}

fn corners(ids: Vec<usize>, names: &[Corner]) -> Vec<CornerDoc> {
    ids.into_iter().map(|i| CornerDoc { hex: names[i].hex, direction: names[i].direction }).collect()
}

impl Game {
    fn pending(&self, color: Color) -> i64 {
        self.pending_discards.iter().find(|&&(c, _)| c == color).map_or(0, |&(_, n)| n)
    }

    pub fn public_view(&self) -> PublicView {
        let state = self.to_doc();
        let road_length = |color| self.road_lengths.iter().find(|&&(c, _)| c == color).map_or(0, |&(_, n)| n);
        let seats = |colors: &[Color]| colors.iter().map(|&c| self.seat_of(c)).collect();
        let players = self
            .players
            .iter()
            .enumerate()
            .map(|(seat, p)| PublicPlayer {
                seat,
                name: p.name.clone(),
                color: p.color,
                victory_points: p.victory_points + if self.is_game_over { p.hidden_points() } else { 0 },
                card_count: p.card_count(),
                road_length: road_length(p.color),
                pending_discard: self.pending(p.color),
                dev_card_count: p.dev_cards.len() + p.new_dev_cards.len(),
                knights_played: p.knights_played,
            })
            .collect();
        let game = PublicGame {
            turn_phase: state.turn_phase,
            dice_roll: state.dice_roll,
            dice: state.dice,
            setup_waiting_for_road: state.setup_waiting_for_road,
            robber_hex: state.robber_hex,
            is_game_over: state.is_game_over,
            board_tiles: state.board_tiles,
            ports: state.ports,
            roads: state.roads,
            settlements: state.settlements,
            longest_road_holder: state.longest_road_holder,
            largest_army_holder: state.largest_army_holder,
            free_roads_left: state.free_roads_left,
            log: state.log,
            roll_counts: state.roll_counts.unwrap_or_default(),
            current_seat: self.current,
            winner_seat: self.winner,
            bank: TRADABLE.iter().map(|&r| (r, self.bank_count(r))).collect(),
            dev_deck_count: self.dev_deck.len(),
            trade_offer: self.trade_offer.as_ref().map(|o| PublicOffer {
                proposer_seat: self.seat_of(o.proposer),
                give: hand_map(&o.give),
                get: hand_map(&o.get),
                accepted_seats: seats(&o.accepted),
                declined_seats: seats(&o.declined),
            }),
        };
        PublicView { players, game }
    }

    pub fn private_view(&self, seat: usize) -> PrivateView {
        let p = &self.players[seat];
        let is_current = self.current == seat && !self.is_game_over;
        PrivateView {
            seat,
            resources: TRADABLE.iter().zip(p.resources).map(|(&r, n)| (r, n)).collect(),
            trade_rates: TRADABLE.iter().map(|&r| (r, self.trade_rate(seat, r))).collect(),
            dev_cards: p.dev_cards.iter().chain(&p.new_dev_cards).copied().collect(),
            hidden_points: p.hidden_points(),
            legal: Legal {
                settlements: corners(self.legal_settlements(seat), &TOPOLOGY.nodes),
                roads: corners(self.legal_roads(seat), &TOPOLOGY.edges),
                cities: corners(self.legal_cities(seat), &TOPOLOGY.nodes),
                robber_hexes: self.legal_robber_hexes(seat),
                steal_targets: if is_current && self.phase == Phase::Steal { self.steal_victims(seat) } else { vec![] },
                must_discard: self.pending(p.color),
                can_buy_dev_card: self.can_buy_dev_card(seat),
                playable_dev_cards: self.playable_dev_cards(seat),
            },
        }
    }
}
