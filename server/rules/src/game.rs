//! The rules (game.py's GameState): turns, building, the robber, trade and
//! development cards. Every check happens in the same order as in game.py,
//! so a refused action gives the same message.

use rand::Rng;
use rand::seq::SliceRandom;

use crate::board::Board;
use crate::chance::{Chance, Chooser};
use crate::error::{Result, RuleError};
use crate::topology::{EDGE_COUNT, Hex, NODE_COUNT, TOPOLOGY};
use crate::types::{BuildingType, COLORS, Color, DevCard, Hand, Phase, PortType, Resource, TRADABLE};

pub const ROAD_COST: Hand = [1, 1, 0, 0, 0];
pub const SETTLEMENT_COST: Hand = [1, 1, 1, 1, 0];
pub const CITY_COST: Hand = [0, 0, 0, 2, 3];
pub const DEV_CARD_COST: Hand = [0, 0, 1, 1, 1];

pub const MAX_ROADS: usize = 15;
pub const MAX_SETTLEMENTS: usize = 5;
pub const MAX_CITIES: usize = 4;
const LONGEST_ROAD_MIN_LENGTH: i64 = 5;
const LONGEST_ROAD_POINTS: i64 = 2;
const LARGEST_ARMY_MIN_KNIGHTS: i64 = 3;
const LARGEST_ARMY_POINTS: i64 = 2;
const ROAD_BUILDING_ROADS: i64 = 2;
pub const BANK_SIZE: i64 = 19;
const LOG_SIZE: usize = 40;
const FRIENDLY_ROBBER_MAX_POINTS: i64 = 2;

/// Cards as a client names them: the five resources and, at index 5, the
/// desert, which a client can name but nobody can hold.
pub type Cards = [i64; 6];

pub fn dev_deck() -> Vec<DevCard> {
    use DevCard::*;
    [[Knight; 14].as_slice(), &[VictoryPoint; 5], &[RoadBuilding; 2], &[YearOfPlenty; 2], &[Monopoly; 2]].concat()
}

/// House rules picked in the lobby (settings.py).
#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    pub victory_points: i64,
    /// On a 7, players holding more cards than this discard half.
    pub discard_limit: i64,
    pub desert: String,
    pub friendly_robber: bool,
    pub turn_seconds: Option<i64>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { victory_points: 10, discard_limit: 7, desert: "random".into(), friendly_robber: false, turn_seconds: None }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Player {
    pub name: String,
    pub color: Color,
    pub id: String,
    pub resources: Hand,
    /// Public points; victory point cards stay hidden until they decide the game.
    pub victory_points: i64,
    pub dev_cards: Vec<DevCard>,
    /// Bought this turn, so not playable yet.
    pub new_dev_cards: Vec<DevCard>,
    pub knights_played: i64,
}

impl Player {
    pub fn new(name: &str, color: Color, id: String) -> Player {
        Player {
            name: name.into(),
            color,
            id,
            resources: [0; 5],
            victory_points: 0,
            dev_cards: vec![],
            new_dev_cards: vec![],
            knights_played: 0,
        }
    }

    pub fn card_count(&self) -> i64 {
        self.resources.iter().sum()
    }

    pub fn hidden_points(&self) -> i64 {
        self.dev_cards.iter().chain(&self.new_dev_cards).filter(|&&c| c == DevCard::VictoryPoint).count() as i64
    }

    pub fn has(&self, cost: &Hand) -> bool {
        self.resources.iter().zip(cost).all(|(have, need)| have >= need)
    }

    /// Like `has`, for cards a client named: nobody holds a desert.
    pub fn has_cards(&self, cards: &Cards) -> bool {
        self.has(&hand(cards)) && cards[5] <= 0
    }

    fn pay(&mut self, cost: &Hand) {
        debug_assert!(self.has(cost));
        for (have, need) in self.resources.iter_mut().zip(cost) {
            *have -= need;
        }
    }

    fn take(&mut self, cards: &Hand) {
        for (have, got) in self.resources.iter_mut().zip(cards) {
            *have += got;
        }
    }
}

/// The resource part of cards a client named.
pub fn hand(cards: &Cards) -> Hand {
    [cards[0], cards[1], cards[2], cards[3], cards[4]]
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Building {
    pub owner: Color,
    pub kind: BuildingType,
}

/// An open offer from the current player, seen by everyone.
#[derive(Debug, Clone, PartialEq)]
pub struct TradeOffer {
    pub proposer: Color,
    pub give: Hand,
    pub get: Hand,
    pub accepted: Vec<Color>,
    pub declined: Vec<Color>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Game {
    pub board: Board,
    pub players: Vec<Player>,
    pub settings: Settings,
    pub current: usize,
    /// Counts the turns that have ended, setup turns included.
    pub turn_number: i64,
    pub dice_roll: Option<i64>,
    pub dice: Vec<i64>,
    /// How often each total was rolled: index 0 counts the 2s, index 10 the 12s.
    pub roll_counts: Vec<i64>,
    pub phase: Phase,

    /// Seats in the order they place in the setup, e.g. [0, 1, 1, 0].
    pub setup_queue: Vec<usize>,
    pub setup_waiting_for_road: bool,
    /// The settlement just placed in setup: the road of this setup turn must touch it.
    pub setup_last_vertex: Option<usize>,

    pub robber: Option<Hex>,
    /// Cards each player still has to give up after a 7, in seat order.
    pub pending_discards: Vec<(Color, i64)>,
    /// Where the turn continues after the robber or free roads.
    pub return_phase: Phase,
    pub free_roads_left: i64,
    pub trade_offer: Option<TradeOffer>,

    /// Drawn from the end.
    pub dev_deck: Vec<DevCard>,
    pub dev_card_played: bool,
    pub largest_army_holder: Option<Color>,
    pub longest_road_holder: Option<Color>,
    pub road_lengths: Vec<(Color, i64)>,

    pub is_game_over: bool,
    pub winner: Option<usize>,
    pub log: Vec<String>,

    /// The owner of the road on each side.
    pub roads: [Option<Color>; EDGE_COUNT],
    /// Sides in the order the roads were built, which is how the state lists them.
    pub road_order: Vec<usize>,
    pub buildings: [Option<Building>; NODE_COUNT],
    pub building_order: Vec<usize>,

    /// Accepted actions not yet taken by the caller (see record.rs).
    pub events: Vec<crate::record::Event>,
    /// True while the server plays a turn for someone who ran out of time.
    pub(crate) auto: bool,
}

impl Game {
    /// A new game on a new board with a shuffled deck.
    pub fn create(names: &[&str], settings: Settings, first_seat: usize, rng: &mut impl Rng) -> Result<Game> {
        check_table(names, first_seat)?;
        let board = Board::standard(&settings.desert, rng)?;
        let mut deck = dev_deck();
        deck.shuffle(rng);
        let ids = names.iter().map(|_| uuid::Builder::from_random_bytes(rng.random()).into_uuid().to_string()).collect();
        Game::start(names, settings, board, deck, first_seat, ids)
    }

    /// A game on a given board and deck, as a replay starts one (create_new_game).
    pub fn start(
        names: &[&str],
        settings: Settings,
        board: Board,
        deck: Vec<DevCard>,
        first_seat: usize,
        ids: Vec<String>,
    ) -> Result<Game> {
        check_table(names, first_seat)?;
        let players: Vec<Player> = names.iter().zip(COLORS).zip(ids).map(|((name, color), id)| Player::new(name, color, id)).collect();
        let robber = board.tiles.iter().find(|t| t.resource == Resource::Desert).map_or(Hex::new(0, 0, 0), |t| t.hex);
        // Snake draft from the first player; the last placement is theirs, so they also take the first turn
        let order: Vec<usize> = (0..players.len()).map(|i| (first_seat + i) % players.len()).collect();
        let setup_queue: Vec<usize> = order.iter().chain(order.iter().rev()).copied().collect();
        Ok(Game {
            board,
            players,
            settings,
            current: setup_queue[0],
            turn_number: 0,
            dice_roll: None,
            dice: vec![],
            roll_counts: vec![0; 11],
            phase: Phase::Setup,
            setup_queue,
            setup_waiting_for_road: false,
            setup_last_vertex: None,
            robber: Some(robber),
            pending_discards: vec![],
            return_phase: Phase::MainPhase,
            free_roads_left: 0,
            trade_offer: None,
            dev_deck: deck,
            dev_card_played: false,
            largest_army_holder: None,
            longest_road_holder: None,
            road_lengths: vec![],
            is_game_over: false,
            winner: None,
            log: vec![],
            roads: [None; EDGE_COUNT],
            road_order: vec![],
            buildings: [None; NODE_COUNT],
            building_order: vec![],
            events: vec![],
            auto: false,
        })
    }

    pub fn seat_of(&self, color: Color) -> usize {
        self.players.iter().position(|p| p.color == color).expect("every color in the game has a seat")
    }

    fn by_color(&mut self, color: Color) -> &mut Player {
        let seat = self.seat_of(color);
        &mut self.players[seat]
    }

    pub fn take_events(&mut self) -> Vec<crate::record::Event> {
        std::mem::take(&mut self.events)
    }

    // --- Turns ---

    pub(crate) fn end_turn(&mut self, seat: usize) -> Result<()> {
        self.verify_turn(seat, Phase::MainPhase)?;
        self.next_turn();
        if !self.is_game_over {
            self.log_line(format!("{}'s turn.", self.players[self.current].name));
        }
        Ok(())
    }

    fn next_turn(&mut self) {
        self.check_victory();
        if self.is_game_over {
            return;
        }
        self.turn_number += 1;
        if self.phase == Phase::Setup {
            self.setup_queue.remove(0);
            self.setup_waiting_for_road = false;
            self.setup_last_vertex = None;
            match self.setup_queue.first() {
                // The first player placed last and keeps the turn
                None => {
                    self.phase = Phase::RollDice;
                    self.dice_roll = None;
                }
                Some(&next) => self.current = next,
            }
        } else {
            self.trade_offer = None;
            let finished = &mut self.players[self.current];
            let bought = std::mem::take(&mut finished.new_dev_cards);
            finished.dev_cards.extend(bought);
            self.dev_card_played = false;
            self.current = (self.current + 1) % self.players.len();
            self.dice_roll = None;
            self.phase = Phase::RollDice;
            // Points gained outside of one's turn (Longest Road) only win on one's own turn
            self.check_victory();
        }
    }

    /// Ends the turn for whoever is holding it up, doing only what the rules
    /// require. Every move goes through the same checks as a player's own.
    pub fn auto_finish_turn(&mut self, chooser: &mut dyn Chooser, chance: &mut dyn Chance) -> Result<()> {
        self.verify_active()?;
        let blockers: Vec<usize> = if self.phase == Phase::Discard {
            self.pending_discards.iter().map(|&(c, _)| self.seat_of(c)).collect()
        } else {
            vec![self.current]
        };
        for seat in blockers {
            self.log_line(format!("{} ran out of time.", self.players[seat].name));
        }
        let turn = self.turn_number;
        self.auto = true;
        let mut result = Ok(());
        while result.is_ok() && !self.is_game_over && self.turn_number == turn {
            result = self.auto_step(chooser, chance);
        }
        self.auto = false;
        result
    }

    fn auto_step(&mut self, chooser: &mut dyn Chooser, chance: &mut dyn Chance) -> Result<()> {
        use crate::actions::Action;
        let seat = self.current;
        match self.phase {
            Phase::Setup if !self.setup_waiting_for_road => {
                let node = chooser.settlement(&self.legal_settlements(seat))?;
                self.apply(seat, &Action::BuildSettlement(Some(node)), chance)
            }
            Phase::Setup => {
                let edge = chooser.road(&self.legal_roads(seat))?;
                self.apply(seat, &Action::BuildRoad(Some(edge)), chance)
            }
            Phase::RollDice => self.apply(seat, &Action::RollDice, chance),
            Phase::Discard => {
                for (color, required) in self.pending_discards.clone() {
                    let loser = self.seat_of(color);
                    let cards = chooser.discard(&self.players[loser].resources, required)?;
                    let [a, b, c, d, e] = cards;
                    self.apply(loser, &Action::Discard([a, b, c, d, e, 0]), chance)?;
                }
                Ok(())
            }
            Phase::MoveRobber => {
                let hex = chooser.robber(&self.legal_robber_hexes(seat))?;
                self.apply(seat, &Action::MoveRobber(hex), chance)
            }
            Phase::Steal => {
                let victims = self.steal_victims(seat);
                if victims.is_empty() {
                    // Only a hand changed outside the rules leaves nobody to steal from
                    self.phase = self.return_phase;
                    Ok(())
                } else {
                    let victim = chooser.victim(&victims)?;
                    self.apply(seat, &Action::Steal(victim), chance)
                }
            }
            Phase::RoadBuilding => {
                let roads = self.legal_roads(seat);
                if roads.is_empty() {
                    // Playing the card needs a free side, so this too only follows an edited state
                    self.free_roads_left = 0;
                    self.phase = self.return_phase;
                    Ok(())
                } else {
                    let edge = chooser.road(&roads)?;
                    self.apply(seat, &Action::BuildRoad(Some(edge)), chance)
                }
            }
            Phase::MainPhase => {
                if self.trade_offer.is_some() {
                    self.apply(seat, &Action::CancelTrade, chance)?;
                }
                self.apply(seat, &Action::EndTurn, chance)
            }
        }
    }

    // --- Dice and the robber ---

    pub(crate) fn roll_dice(&mut self, seat: usize, chance: &mut dyn Chance) -> Result<i64> {
        self.verify_active()?;
        if seat != self.current {
            return Err(RuleError::NotYourTurn);
        }
        if self.phase != Phase::RollDice {
            return Err(RuleError::CannotRoll);
        }
        let (d1, d2) = (chance.die()?, chance.die()?);
        let roll = d1 + d2;
        self.dice_roll = Some(roll);
        self.dice = vec![d1, d2];
        self.roll_counts[(roll - 2) as usize] += 1;
        self.log_line(format!("{} rolled {roll}.", self.players[seat].name));
        if roll == 7 {
            self.return_phase = Phase::MainPhase;
            self.start_robber_sequence();
        } else {
            self.phase = Phase::MainPhase;
            self.distribute_resources(roll);
        }
        Ok(roll)
    }

    fn start_robber_sequence(&mut self) {
        let limit = self.settings.discard_limit;
        self.pending_discards = self.players.iter().filter(|p| p.card_count() > limit).map(|p| (p.color, p.card_count() / 2)).collect();
        self.phase = if self.pending_discards.is_empty() { Phase::MoveRobber } else { Phase::Discard };
    }

    /// Every card is either in a hand or in the bank.
    pub fn bank_count(&self, resource: Resource) -> i64 {
        let Some(slot) = resource.card() else { return BANK_SIZE };
        (BANK_SIZE - self.players.iter().map(|p| p.resources[slot]).sum::<i64>()).max(0)
    }

    fn distribute_resources(&mut self, roll: i64) {
        // Kept in the order game.py meets them, which decides the order of the log lines
        let mut payouts: Vec<(Resource, Vec<(Color, i64)>)> = Vec::new();
        for tile in &self.board.tiles {
            if tile.number != Some(roll) || Some(tile.hex) == self.robber || tile.resource == Resource::Desert {
                continue;
            }
            let at = TOPOLOGY.hex(tile.hex).expect("tiles are on the island");
            for node in TOPOLOGY.hex_nodes[at] {
                let Some(building) = self.buildings[node] else { continue };
                let amount = if building.kind == BuildingType::City { 2 } else { 1 };
                let shares = match payouts.iter().position(|(r, _)| *r == tile.resource) {
                    Some(i) => &mut payouts[i].1,
                    None => {
                        payouts.push((tile.resource, vec![]));
                        &mut payouts.last_mut().expect("just pushed").1
                    }
                };
                match shares.iter_mut().find(|(c, _)| *c == building.owner) {
                    Some((_, n)) => *n += amount,
                    None => shares.push((building.owner, amount)),
                }
            }
        }
        for (resource, shares) in payouts {
            self.pay_out(resource, &shares);
        }
    }

    /// When the bank cannot pay everyone, nobody gets that resource. A single
    /// receiver still takes whatever is left.
    fn pay_out(&mut self, resource: Resource, shares: &[(Color, i64)]) {
        let available = self.bank_count(resource);
        if shares.iter().map(|(_, n)| n).sum::<i64>() > available && shares.len() > 1 {
            self.log_line(format!("The bank has too little {resource} to pay out."));
            return;
        }
        let slot = resource.card().expect("deserts pay nothing");
        for &(color, amount) in shares {
            self.by_color(color).resources[slot] += amount.min(available);
        }
    }

    pub(crate) fn discard(&mut self, seat: usize, cards: &Cards) -> Result<()> {
        self.verify_active()?;
        if self.phase != Phase::Discard {
            return Err(RuleError::NothingToDiscard);
        }
        let color = self.players[seat].color;
        let at = self.pending_discards.iter().position(|&(c, _)| c == color);
        let required = at.map_or(0, |i| self.pending_discards[i].1);
        if required == 0 {
            return Err(RuleError::NoDiscardOwed);
        }
        if cards.iter().any(|&n| n < 0) {
            return Err(RuleError::NegativeDiscard);
        }
        if cards.iter().sum::<i64>() != required {
            return Err(RuleError::DiscardExactly(required));
        }
        if !self.players[seat].has_cards(cards) {
            return Err(RuleError::MissingCards);
        }
        self.players[seat].pay(&hand(cards));
        self.pending_discards.remove(at.expect("required > 0"));
        self.log_line(format!("{} discarded {required} cards.", self.players[seat].name));
        if self.pending_discards.is_empty() {
            self.phase = Phase::MoveRobber;
        }
        Ok(())
    }

    pub(crate) fn move_robber(&mut self, seat: usize, hex: Hex) -> Result<()> {
        self.verify_turn(seat, Phase::MoveRobber)?;
        if Some(hex) == self.robber {
            return Err(RuleError::RobberMustMove);
        }
        if TOPOLOGY.hex(hex).is_none() {
            return Err(RuleError::InvalidHex);
        }
        if !self.legal_robber_hexes(seat).contains(&hex) {
            return Err(RuleError::FriendlyRobber);
        }
        self.robber = Some(hex);
        self.log_line(format!("{} moved the robber.", self.players[seat].name));
        self.phase = if self.steal_victims(seat).is_empty() { self.return_phase } else { Phase::Steal };
        Ok(())
    }

    /// Opponents with cards and a building on the robber hex.
    pub fn steal_victims(&self, thief: usize) -> Vec<usize> {
        let Some(robber) = self.robber else { return vec![] };
        let around = self.owners_around(robber);
        (0..self.players.len())
            .filter(|&p| {
                p != thief && self.players[p].card_count() > 0 && around.contains(&self.players[p].color) && !self.is_protected(thief, p)
            })
            .collect()
    }

    /// The friendly robber spares opponents who are far behind. Only the
    /// points everyone can see count, so hidden cards cannot give a player away.
    fn is_protected(&self, thief: usize, player: usize) -> bool {
        self.settings.friendly_robber && player != thief && self.players[player].victory_points <= FRIENDLY_ROBBER_MAX_POINTS
    }

    /// The colors with a building on a corner of the hex.
    fn owners_around(&self, hex: Hex) -> Vec<Color> {
        let Some(at) = TOPOLOGY.hex(hex) else { return vec![] };
        let mut owners = Vec::with_capacity(3);
        for node in TOPOLOGY.hex_nodes[at] {
            if let Some(b) = self.buildings[node]
                && !owners.contains(&b.owner)
            {
                owners.push(b.owner);
            }
        }
        owners
    }

    pub(crate) fn steal(&mut self, thief: usize, victim: usize, chance: &mut dyn Chance) -> Result<Resource> {
        self.verify_turn(thief, Phase::Steal)?;
        let Some(robber) = self.robber else { return Err(RuleError::Record("Robber is not placed on the board.".into())) };
        if thief == victim {
            return Err(RuleError::StealFromYourself);
        }
        if !self.owners_around(robber).contains(&self.players[victim].color) {
            return Err(RuleError::VictimNotOnRobber);
        }
        if self.players[victim].card_count() == 0 {
            return Err(RuleError::VictimHasNoCards);
        }
        if self.is_protected(thief, victim) {
            return Err(RuleError::FriendlyRobber);
        }
        let stolen = chance.steal(&self.players[victim].resources)?;
        let slot = stolen.card().expect("a card from a hand");
        self.players[victim].resources[slot] -= 1;
        self.players[thief].resources[slot] += 1;
        self.log_line(format!("{} stole a card from {}.", self.players[thief].name, self.players[victim].name));
        self.phase = self.return_phase;
        Ok(stolen)
    }

    // --- Building ---

    /// `edge` is None when the client named a side off the board.
    pub(crate) fn place_road(&mut self, seat: usize, edge: Option<usize>) -> Result<()> {
        self.verify_active()?;
        let free = match self.phase {
            Phase::Setup => {
                if seat != self.current {
                    return Err(RuleError::NotYourTurn);
                }
                if !self.setup_waiting_for_road {
                    return Err(RuleError::SettlementFirst);
                }
                true
            }
            Phase::RoadBuilding => {
                self.verify_turn(seat, Phase::RoadBuilding)?;
                true
            }
            _ => {
                self.verify_turn(seat, Phase::MainPhase)?;
                false
            }
        };
        let edge = self.road_location(seat, edge)?;
        if !free {
            if !self.players[seat].has(&ROAD_COST) {
                return Err(RuleError::RoadCost);
            }
            self.players[seat].pay(&ROAD_COST);
        }
        self.roads[edge] = Some(self.players[seat].color);
        self.road_order.push(edge);
        self.log_line(format!("{} built a road.", self.players[seat].name));
        self.update_longest_road();

        if self.phase == Phase::Setup {
            self.next_turn();
            return Ok(());
        }
        if self.phase == Phase::RoadBuilding {
            self.free_roads_left -= 1;
            if self.free_roads_left == 0 || self.free_road_edges(seat).is_empty() {
                self.free_roads_left = 0;
                self.phase = self.return_phase;
            }
        }
        self.check_victory();
        Ok(())
    }

    fn road_location(&self, seat: usize, edge: Option<usize>) -> Result<usize> {
        let edge = edge.ok_or(RuleError::EdgeOffBoard)?;
        if self.roads[edge].is_some() {
            return Err(RuleError::EdgeOccupied);
        }
        let color = self.players[seat].color;
        if self.count_roads(color) >= MAX_ROADS {
            return Err(RuleError::NoRoadsLeft);
        }
        if self.phase == Phase::Setup
            && self.setup_waiting_for_road
            && !self.setup_last_vertex.is_some_and(|v| TOPOLOGY.edge_nodes[edge].contains(&v))
        {
            return Err(RuleError::RoadAwayFromSettlement);
        }
        if !self.road_connects(color, edge) {
            return Err(RuleError::RoadNotConnected);
        }
        Ok(edge)
    }

    /// A road must touch the player's building, or their road through a corner
    /// that no opponent has built on.
    fn road_connects(&self, color: Color, edge: usize) -> bool {
        TOPOLOGY.edge_nodes[edge].iter().any(|&node| match self.buildings[node] {
            Some(b) => b.owner == color,
            None => TOPOLOGY.node_edges[node].iter().any(|&e| e != edge && self.roads[e] == Some(color)),
        })
    }

    fn free_road_edges(&self, seat: usize) -> Vec<usize> {
        (0..EDGE_COUNT).filter(|&e| self.road_location(seat, Some(e)).is_ok()).collect()
    }

    pub(crate) fn place_settlement(&mut self, seat: usize, node: Option<usize>) -> Result<()> {
        self.verify_active()?;
        let free = if self.phase == Phase::Setup {
            if seat != self.current {
                return Err(RuleError::NotYourTurn);
            }
            if self.setup_waiting_for_road {
                return Err(RuleError::RoadFirst);
            }
            true
        } else {
            self.verify_turn(seat, Phase::MainPhase)?;
            false
        };
        let node = self.settlement_location(seat, node, free)?;
        if !free {
            if !self.players[seat].has(&SETTLEMENT_COST) {
                return Err(RuleError::SettlementCost);
            }
            self.players[seat].pay(&SETTLEMENT_COST);
        }
        let color = self.players[seat].color;
        self.buildings[node] = Some(Building { owner: color, kind: BuildingType::Settlement });
        self.building_order.push(node);
        self.players[seat].victory_points += 1;
        self.log_line(format!("{} built a settlement.", self.players[seat].name));

        if self.phase == Phase::Setup {
            // The second settlement of the setup pays out its tiles
            if self.building_order.iter().filter(|&&n| self.buildings[n].is_some_and(|b| b.owner == color)).count() == 2 {
                self.give_initial_resources(seat, node);
            }
            self.setup_waiting_for_road = true;
            self.setup_last_vertex = Some(node);
        }
        // A new settlement may cut an opponent's road in two
        self.update_longest_road();
        self.check_victory();
        Ok(())
    }

    fn settlement_location(&self, seat: usize, node: Option<usize>, free: bool) -> Result<usize> {
        let node = node.ok_or(RuleError::NodeOffBoard)?;
        if self.buildings[node].is_some() {
            return Err(RuleError::NodeOccupied);
        }
        if TOPOLOGY.node_neighbors[node].iter().any(|&n| self.buildings[n].is_some()) {
            return Err(RuleError::DistanceRule);
        }
        let color = self.players[seat].color;
        if self.count_buildings(color, BuildingType::Settlement) >= MAX_SETTLEMENTS {
            return Err(RuleError::NoSettlementsLeft);
        }
        if !free && !TOPOLOGY.node_edges[node].iter().any(|&e| self.roads[e] == Some(color)) {
            return Err(RuleError::SettlementNotConnected);
        }
        Ok(node)
    }

    fn give_initial_resources(&mut self, seat: usize, node: usize) {
        for (_, at) in TOPOLOGY.node_hexes[node] {
            let Some(at) = at else { continue };
            let resource = self.board.tile(at).resource;
            if resource != Resource::Desert && self.bank_count(resource) > 0 {
                self.players[seat].resources[resource.card().expect("not a desert")] += 1;
            }
        }
    }

    pub(crate) fn upgrade_city(&mut self, seat: usize, node: Option<usize>) -> Result<()> {
        self.verify_turn(seat, Phase::MainPhase)?;
        let Some(node) = node.filter(|&n| self.buildings[n].is_some()) else { return Err(RuleError::NoSettlementHere) };
        let building = self.buildings[node].expect("checked above");
        let color = self.players[seat].color;
        if building.owner != color {
            return Err(RuleError::NotYourSettlement);
        }
        if building.kind == BuildingType::City {
            return Err(RuleError::AlreadyCity);
        }
        if self.count_buildings(color, BuildingType::City) >= MAX_CITIES {
            return Err(RuleError::NoCitiesLeft);
        }
        if !self.players[seat].has(&CITY_COST) {
            return Err(RuleError::CityCost);
        }
        self.players[seat].pay(&CITY_COST);
        self.buildings[node] = Some(Building { owner: color, kind: BuildingType::City });
        self.players[seat].victory_points += 1;
        self.log_line(format!("{} built a city.", self.players[seat].name));
        self.check_victory();
        Ok(())
    }

    // --- Trade ---

    /// How many cards of `give` the bank wants for one card, given the player's ports.
    pub fn trade_rate(&self, seat: usize, give: Resource) -> i64 {
        let color = self.players[seat].color;
        let owned = |kind: PortType| {
            self.board.ports.iter().any(|p| p.kind == kind && p.nodes.iter().any(|&n| self.buildings[n].is_some_and(|b| b.owner == color)))
        };
        let special = TRADABLE
            .iter()
            .position(|&r| r == give)
            .map(|i| [PortType::Wood, PortType::Brick, PortType::Sheep, PortType::Wheat, PortType::Ore][i]);
        if special.is_some_and(owned) {
            2
        } else if owned(PortType::Generic) {
            3
        } else {
            4
        }
    }

    pub(crate) fn trade_with_bank(&mut self, seat: usize, give: Resource, get: Resource) -> Result<()> {
        self.verify_turn(seat, Phase::MainPhase)?;
        let (Some(give_slot), Some(get_slot)) = (give.card(), get.card()) else { return Err(RuleError::NotTradable) };
        if give == get {
            return Err(RuleError::SameResource);
        }
        let cost = self.trade_rate(seat, give);
        if self.players[seat].resources[give_slot] < cost {
            return Err(RuleError::BankRate(give, cost));
        }
        if self.bank_count(get) == 0 {
            return Err(RuleError::BankHasNone(get));
        }
        let player = &mut self.players[seat];
        player.resources[give_slot] -= cost;
        player.resources[get_slot] += 1;
        self.log_line(format!("{} traded {cost} {give} for 1 {get}.", self.players[seat].name));
        Ok(())
    }

    pub(crate) fn offer_trade(&mut self, seat: usize, give: &Cards, get: &Cards) -> Result<()> {
        self.verify_turn(seat, Phase::MainPhase)?;
        if give.iter().all(|&n| n == 0) || get.iter().all(|&n| n == 0) {
            return Err(RuleError::OneSidedTrade);
        }
        if give.iter().chain(get).any(|&n| n < 0) {
            return Err(RuleError::NegativeTrade);
        }
        if give.iter().zip(get).any(|(&a, &b)| a != 0 && b != 0) {
            return Err(RuleError::SameOnBothSides);
        }
        if give[5] != 0 || get[5] != 0 {
            return Err(RuleError::NotTradable);
        }
        if !self.players[seat].has_cards(give) {
            return Err(RuleError::MissingCards);
        }
        self.trade_offer =
            Some(TradeOffer { proposer: self.players[seat].color, give: hand(give), get: hand(get), accepted: vec![], declined: vec![] });
        self.log_line(format!("{} offers a trade.", self.players[seat].name));
        Ok(())
    }

    pub(crate) fn respond_trade(&mut self, seat: usize, accept: bool) -> Result<()> {
        self.verify_active()?;
        let player = &self.players[seat];
        let Some(offer) = &mut self.trade_offer else { return Err(RuleError::NoOffer) };
        if player.color == offer.proposer {
            return Err(RuleError::OwnOffer);
        }
        if accept && !player.has(&offer.get) {
            return Err(RuleError::CannotAffordOffer);
        }
        let color = player.color;
        offer.accepted.retain(|&c| c != color);
        offer.declined.retain(|&c| c != color);
        if accept {
            offer.accepted.push(color)
        } else {
            offer.declined.push(color)
        }
        Ok(())
    }

    pub(crate) fn confirm_trade(&mut self, seat: usize, partner: usize) -> Result<()> {
        self.verify_turn(seat, Phase::MainPhase)?;
        let Some(offer) = self.trade_offer.clone() else { return Err(RuleError::NoOffer) };
        if !offer.accepted.contains(&self.players[partner].color) {
            return Err(RuleError::NotAccepted);
        }
        // The offer may be old: both hands could have changed since it was made
        if !self.players[seat].has(&offer.give) || !self.players[partner].has(&offer.get) {
            return Err(RuleError::OfferStale);
        }
        self.players[seat].pay(&offer.give);
        self.players[partner].pay(&offer.get);
        self.players[partner].take(&offer.give);
        self.players[seat].take(&offer.get);
        self.trade_offer = None;
        self.log_line(format!("{} traded with {}.", self.players[seat].name, self.players[partner].name));
        Ok(())
    }

    pub(crate) fn cancel_trade(&mut self, seat: usize) -> Result<()> {
        self.verify_active()?;
        match &self.trade_offer {
            Some(offer) if offer.proposer == self.players[seat].color => {
                self.trade_offer = None;
                Ok(())
            }
            _ => Err(RuleError::NoOpenOffer),
        }
    }

    // --- Development cards ---

    pub(crate) fn buy_dev_card(&mut self, seat: usize) -> Result<DevCard> {
        self.verify_turn(seat, Phase::MainPhase)?;
        if self.dev_deck.is_empty() {
            return Err(RuleError::DeckEmpty);
        }
        if !self.players[seat].has(&DEV_CARD_COST) {
            return Err(RuleError::DevCardCost);
        }
        self.players[seat].pay(&DEV_CARD_COST);
        let card = self.dev_deck.pop().expect("checked above");
        self.players[seat].new_dev_cards.push(card);
        self.log_line(format!("{} bought a development card.", self.players[seat].name));
        self.check_victory();
        Ok(card)
    }

    /// A card can be played before or after rolling, one per turn.
    fn spend_dev_card(&mut self, seat: usize, card: DevCard) -> Result<()> {
        self.verify_active()?;
        if seat != self.current {
            return Err(RuleError::NotYourTurn);
        }
        if !matches!(self.phase, Phase::RollDice | Phase::MainPhase) {
            return Err(RuleError::WrongPhase(self.phase));
        }
        if self.dev_card_played {
            return Err(RuleError::AlreadyPlayedCard);
        }
        let player = &mut self.players[seat];
        let Some(at) = player.dev_cards.iter().position(|&c| c == card) else {
            return Err(if player.new_dev_cards.contains(&card) { RuleError::CardTooNew } else { RuleError::NoSuchCard });
        };
        player.dev_cards.remove(at);
        self.dev_card_played = true;
        Ok(())
    }

    pub(crate) fn play_knight(&mut self, seat: usize) -> Result<()> {
        self.spend_dev_card(seat, DevCard::Knight)?;
        self.players[seat].knights_played += 1;
        self.log_line(format!("{} played a Knight.", self.players[seat].name));
        self.update_largest_army(seat);
        self.return_phase = self.phase;
        self.phase = Phase::MoveRobber;
        self.check_victory();
        Ok(())
    }

    pub(crate) fn play_road_building(&mut self, seat: usize) -> Result<()> {
        if self.free_road_edges(seat).is_empty() {
            return Err(RuleError::NowhereToBuild);
        }
        self.spend_dev_card(seat, DevCard::RoadBuilding)?;
        self.log_line(format!("{} played Road Building.", self.players[seat].name));
        self.free_roads_left = ROAD_BUILDING_ROADS;
        self.return_phase = self.phase;
        self.phase = Phase::RoadBuilding;
        Ok(())
    }

    pub(crate) fn play_year_of_plenty(&mut self, seat: usize, first: Resource, second: Resource) -> Result<()> {
        let wanted = [first, second];
        if wanted.iter().any(|r| r.card().is_none()) {
            return Err(RuleError::NotTakeable);
        }
        if wanted.iter().any(|&r| self.bank_count(r) < wanted.iter().filter(|&&w| w == r).count() as i64) {
            return Err(RuleError::BankShort);
        }
        self.spend_dev_card(seat, DevCard::YearOfPlenty)?;
        for r in wanted {
            self.players[seat].resources[r.card().expect("checked above")] += 1;
        }
        self.log_line(format!("{} played Year of Plenty.", self.players[seat].name));
        Ok(())
    }

    pub(crate) fn play_monopoly(&mut self, seat: usize, resource: Resource) -> Result<()> {
        let Some(slot) = resource.card() else { return Err(RuleError::NotTakeable) };
        self.spend_dev_card(seat, DevCard::Monopoly)?;
        let mut taken = 0;
        for (i, other) in self.players.iter_mut().enumerate() {
            if i != seat {
                taken += std::mem::take(&mut other.resources[slot]);
            }
        }
        self.players[seat].resources[slot] += taken;
        self.log_line(format!("{} played Monopoly on {resource} and took {taken}.", self.players[seat].name));
        Ok(())
    }

    /// The first to 3 knights holds it; a challenger must have strictly more.
    fn update_largest_army(&mut self, seat: usize) {
        let knights = self.players[seat].knights_played;
        let color = self.players[seat].color;
        if self.largest_army_holder == Some(color) || knights < LARGEST_ARMY_MIN_KNIGHTS {
            return;
        }
        if let Some(holder) = self.largest_army_holder {
            let previous = self.by_color(holder);
            if knights <= previous.knights_played {
                return;
            }
            previous.victory_points -= LARGEST_ARMY_POINTS;
        }
        self.players[seat].victory_points += LARGEST_ARMY_POINTS;
        self.largest_army_holder = Some(color);
        self.log_line(format!("{} has the Largest Army ({knights}).", self.players[seat].name));
    }

    // --- Legal moves ---

    pub fn legal_settlements(&self, seat: usize) -> Vec<usize> {
        if self.is_game_over || seat != self.current {
            return vec![];
        }
        let free = match self.phase {
            Phase::Setup if self.setup_waiting_for_road => return vec![],
            Phase::Setup => true,
            Phase::MainPhase if self.players[seat].has(&SETTLEMENT_COST) => false,
            _ => return vec![],
        };
        (0..NODE_COUNT).filter(|&n| self.settlement_location(seat, Some(n), free).is_ok()).collect()
    }

    pub fn legal_roads(&self, seat: usize) -> Vec<usize> {
        if self.is_game_over || seat != self.current {
            return vec![];
        }
        match self.phase {
            Phase::Setup if !self.setup_waiting_for_road => vec![],
            Phase::Setup | Phase::RoadBuilding => self.free_road_edges(seat),
            Phase::MainPhase if self.players[seat].has(&ROAD_COST) => self.free_road_edges(seat),
            _ => vec![],
        }
    }

    pub fn can_buy_dev_card(&self, seat: usize) -> bool {
        !self.is_game_over
            && seat == self.current
            && self.phase == Phase::MainPhase
            && !self.dev_deck.is_empty()
            && self.players[seat].has(&DEV_CARD_COST)
    }

    /// Sorted by name, as game.py lists them.
    pub fn playable_dev_cards(&self, seat: usize) -> Vec<DevCard> {
        if self.is_game_over || seat != self.current || self.dev_card_played || !matches!(self.phase, Phase::RollDice | Phase::MainPhase) {
            return vec![];
        }
        let held = &self.players[seat].dev_cards;
        [DevCard::Knight, DevCard::Monopoly, DevCard::RoadBuilding, DevCard::YearOfPlenty]
            .into_iter()
            .filter(|c| held.contains(c))
            .filter(|&c| c != DevCard::RoadBuilding || !self.free_road_edges(seat).is_empty())
            .collect()
    }

    /// The player's settlements, in the order they were built.
    pub fn legal_cities(&self, seat: usize) -> Vec<usize> {
        let color = self.players[seat].color;
        if self.is_game_over
            || seat != self.current
            || self.phase != Phase::MainPhase
            || !self.players[seat].has(&CITY_COST)
            || self.count_buildings(color, BuildingType::City) >= MAX_CITIES
        {
            return vec![];
        }
        let mine = Some(Building { owner: color, kind: BuildingType::Settlement });
        self.building_order.iter().copied().filter(|&n| self.buildings[n] == mine).collect()
    }

    pub fn legal_robber_hexes(&self, seat: usize) -> Vec<Hex> {
        if self.is_game_over || seat != self.current || self.phase != Phase::MoveRobber {
            return vec![];
        }
        let hexes: Vec<&crate::board::Tile> = self.board.tiles.iter().filter(|t| Some(t.hex) != self.robber).collect();
        if !self.settings.friendly_robber {
            return hexes.iter().map(|t| t.hex).collect();
        }
        let allowed: Vec<Hex> = hexes
            .iter()
            .filter(|t| {
                t.resource == Resource::Desert || !self.owners_around(t.hex).iter().any(|&c| self.is_protected(seat, self.seat_of(c)))
            })
            .map(|t| t.hex)
            .collect();
        // When everyone is protected the robber still has to move somewhere
        if allowed.is_empty() { hexes.iter().map(|t| t.hex).collect() } else { allowed }
    }

    // --- Helpers ---

    pub(crate) fn log_line(&mut self, message: String) {
        self.log.push(message);
        if self.log.len() > LOG_SIZE {
            self.log.drain(..self.log.len() - LOG_SIZE);
        }
    }

    fn verify_active(&self) -> Result<()> {
        if self.is_game_over { Err(RuleError::GameOver) } else { Ok(()) }
    }

    fn verify_turn(&self, seat: usize, phase: Phase) -> Result<()> {
        self.verify_active()?;
        if seat != self.current {
            return Err(RuleError::NotYourTurn);
        }
        if self.phase != phase {
            return Err(RuleError::WrongPhase(self.phase));
        }
        Ok(())
    }

    fn check_victory(&mut self) {
        let p = &self.players[self.current];
        if !self.is_game_over && p.victory_points + p.hidden_points() >= self.settings.victory_points {
            self.is_game_over = true;
            self.winner = Some(self.current);
            self.log_line(format!("{} won the game!", self.players[self.current].name));
        }
    }

    fn count_roads(&self, color: Color) -> usize {
        self.road_order.iter().filter(|&&e| self.roads[e] == Some(color)).count()
    }

    fn count_buildings(&self, color: Color, kind: BuildingType) -> usize {
        self.building_order.iter().filter(|&&n| self.buildings[n] == Some(Building { owner: color, kind })).count()
    }

    /// Reassigns the Longest Road award (5+ segments, worth 2 points). The
    /// holder keeps it on a tie; if a broken road leaves several other players
    /// tied for first, the award is set aside until one of them leads.
    fn update_longest_road(&mut self) {
        self.road_lengths = self.players.iter().map(|p| (p.color, self.longest_road(p.color))).collect();
        let best = self.road_lengths.iter().map(|&(_, n)| n).max().unwrap_or(0);
        let holder = self.longest_road_holder;
        let length = |color: Color| self.road_lengths.iter().find(|&&(c, _)| c == color).map_or(0, |&(_, n)| n);

        let new_holder = if best < LONGEST_ROAD_MIN_LENGTH {
            None
        } else if holder.is_some_and(|h| length(h) == best) {
            holder
        } else {
            let leaders: Vec<Color> = self.road_lengths.iter().filter(|&&(_, n)| n == best).map(|&(c, _)| c).collect();
            if leaders.len() == 1 { Some(leaders[0]) } else { None }
        };
        if new_holder == holder {
            return;
        }
        if let Some(h) = holder {
            self.by_color(h).victory_points -= LONGEST_ROAD_POINTS;
        }
        if let Some(h) = new_holder {
            let owner = self.by_color(h);
            owner.victory_points += LONGEST_ROAD_POINTS;
            let name = owner.name.clone();
            self.log_line(format!("{name} has the Longest Road ({best})."));
        }
        self.longest_road_holder = new_holder;
    }

    /// The longest trail of the player's roads, each side used once. An
    /// opponent's building on a corner stops the trail there.
    pub fn longest_road(&self, color: Color) -> i64 {
        let mut best = 0;
        for &edge in &self.road_order {
            if self.roads[edge] == Some(color) {
                for start in TOPOLOGY.edge_nodes[edge] {
                    best = best.max(self.trail_from(start, color, 0));
                }
            }
        }
        best
    }

    /// `used` has one bit per side, so the search copies 16 bytes instead of a set.
    fn trail_from(&self, node: usize, color: Color, used: u128) -> i64 {
        if used != 0 && self.buildings[node].is_some_and(|b| b.owner != color) {
            return 0;
        }
        let mut best = 0;
        for &edge in &TOPOLOGY.node_edges[node] {
            if self.roads[edge] != Some(color) || used & (1 << edge) != 0 {
                continue;
            }
            let [a, b] = TOPOLOGY.edge_nodes[edge];
            let other = if a == node { b } else { a };
            best = best.max(1 + self.trail_from(other, color, used | (1 << edge)));
        }
        best
    }
}

fn check_table(names: &[&str], first_seat: usize) -> Result<()> {
    if !(2..=4).contains(&names.len()) {
        return Err(RuleError::PlayerCount);
    }
    if first_seat >= names.len() {
        return Err(RuleError::FirstSeat);
    }
    Ok(())
}
