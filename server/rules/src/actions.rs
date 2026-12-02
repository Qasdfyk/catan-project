//! Untrusted client actions turned into typed ones (actions.py), and the one
//! entry point that applies an action and records it (recording.py).

use serde_json::{Map, Value, json};

use crate::chance::Chance;
use crate::error::{Result, RuleError};
use crate::game::{Cards, Game};
use crate::record::Event;
use crate::topology::{Hex, TOPOLOGY};
use crate::types::{Resource, TRADABLE};

/// More cards than this in one entry is not a mistake but an attack.
const MAX_CARDS_IN_ONE_DISCARD: i64 = 200;

/// A position is None when the client named a corner or side off the board:
/// the rules refuse it with their own message.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    RollDice,
    EndTurn,
    BuildSettlement(Option<usize>),
    BuildRoad(Option<usize>),
    UpgradeCity(Option<usize>),
    Discard(Cards),
    MoveRobber(Hex),
    Steal(usize),
    OfferTrade(Cards, Cards),
    RespondTrade(bool),
    ConfirmTrade(usize),
    CancelTrade,
    BuyDevCard,
    PlayKnight,
    PlayRoadBuilding,
    PlayYearOfPlenty(Resource, Resource),
    PlayMonopoly(Resource),
    TradeWithBank(Resource, Resource),
}

/// An integer, and not a bool or a float, as actions.py's _is_int.
fn int(value: Option<&Value>) -> Option<i64> {
    value.and_then(Value::as_i64)
}

fn parse_hex(value: Option<&Value>) -> Result<Hex> {
    let Some(Value::Object(map)) = value else { return Err(RuleError::InvalidPosition) };
    let (Some(q), Some(r), Some(s)) = (int(map.get("q")), int(map.get("r")), int(map.get("s"))) else {
        return Err(RuleError::InvalidPosition);
    };
    if i128::from(q) + i128::from(r) + i128::from(s) != 0 {
        return Err(RuleError::InvalidPosition);
    }
    Ok(Hex::new(q, r, s))
}

fn parse_corner(payload: &Value) -> Result<(Hex, u8)> {
    let hex = parse_hex(payload.get("hex"))?;
    match int(payload.get("direction")) {
        Some(d @ 0..=5) => Ok((hex, d as u8)),
        _ => Err(RuleError::InvalidPosition),
    }
}

fn parse_resource(value: Option<&Value>) -> Result<Resource> {
    value.and_then(Value::as_str).and_then(Resource::parse).ok_or(RuleError::UnknownResource)
}

/// The slot of a resource in `Cards`: the desert comes last.
fn slot(resource: Resource) -> usize {
    resource.card().unwrap_or(5)
}

fn parse_cards(value: Option<&Value>) -> Result<Cards> {
    let Some(Value::Object(map)) = value else { return Err(RuleError::InvalidCards) };
    let mut cards = [0; 6];
    // In the order the client wrote them, so the first bad entry decides the message
    for (name, amount) in map {
        let amount = int(Some(amount)).filter(|n| n.abs() <= MAX_CARDS_IN_ONE_DISCARD).ok_or(RuleError::InvalidCards)?;
        if amount != 0 {
            cards[slot(Resource::parse(name).ok_or(RuleError::UnknownResource)?)] = amount;
        }
    }
    Ok(cards)
}

fn parse_seat(value: Option<&Value>, players: usize) -> Result<usize> {
    match int(value) {
        Some(seat) if (0..players as i64).contains(&seat) => Ok(seat as usize),
        _ => Err(RuleError::UnknownPlayer),
    }
}

impl Action {
    pub fn parse(kind: &str, payload: &Value, players: usize) -> Result<Action> {
        let node = |p: &Value| parse_corner(p).map(|(h, d)| TOPOLOGY.node(h, d));
        let edge = |p: &Value| parse_corner(p).map(|(h, d)| TOPOLOGY.edge(h, d));
        Ok(match kind {
            "roll_dice" => Action::RollDice,
            "end_turn" => Action::EndTurn,
            "build_settlement" => Action::BuildSettlement(node(payload)?),
            "build_road" => Action::BuildRoad(edge(payload)?),
            "upgrade_city" => Action::UpgradeCity(node(payload)?),
            "discard" => Action::Discard(parse_cards(payload.get("cards"))?),
            "move_robber" => Action::MoveRobber(parse_hex(payload.get("hex"))?),
            "steal" => Action::Steal(parse_seat(payload.get("victim_seat"), players)?),
            "offer_trade" => {
                let give = parse_cards(payload.get("give"))?;
                Action::OfferTrade(give, parse_cards(payload.get("get"))?)
            }
            "respond_trade" => Action::RespondTrade(payload.get("accept") == Some(&Value::Bool(true))),
            "confirm_trade" => Action::ConfirmTrade(parse_seat(payload.get("partner_seat"), players)?),
            "cancel_trade" => Action::CancelTrade,
            "buy_dev_card" => Action::BuyDevCard,
            "play_knight" => Action::PlayKnight,
            "play_road_building" => Action::PlayRoadBuilding,
            "play_year_of_plenty" => {
                let first = parse_resource(payload.get("first"))?;
                Action::PlayYearOfPlenty(first, parse_resource(payload.get("second"))?)
            }
            "play_monopoly" => Action::PlayMonopoly(parse_resource(payload.get("resource"))?),
            "trade_with_bank" => {
                let give = parse_resource(payload.get("give"))?;
                Action::TradeWithBank(give, parse_resource(payload.get("get"))?)
            }
            _ => return Err(RuleError::UnknownAction),
        })
    }

    pub fn name(&self) -> &'static str {
        match self {
            Action::RollDice => "roll_dice",
            Action::EndTurn => "end_turn",
            Action::BuildSettlement(_) => "build_settlement",
            Action::BuildRoad(_) => "build_road",
            Action::UpgradeCity(_) => "upgrade_city",
            Action::Discard(_) => "discard",
            Action::MoveRobber(_) => "move_robber",
            Action::Steal(_) => "steal",
            Action::OfferTrade(..) => "offer_trade",
            Action::RespondTrade(_) => "respond_trade",
            Action::ConfirmTrade(_) => "confirm_trade",
            Action::CancelTrade => "cancel_trade",
            Action::BuyDevCard => "buy_dev_card",
            Action::PlayKnight => "play_knight",
            Action::PlayRoadBuilding => "play_road_building",
            Action::PlayYearOfPlenty(..) => "play_year_of_plenty",
            Action::PlayMonopoly(_) => "play_monopoly",
            Action::TradeWithBank(..) => "trade_with_bank",
        }
    }

    /// The payload as the record writes it: positions in their canonical form.
    /// Only called for accepted actions, so every position is on the board.
    fn payload(&self) -> Value {
        let corner = |c: crate::topology::Corner| json!({"hex": c.hex, "direction": c.direction});
        match *self {
            Action::BuildSettlement(Some(n)) | Action::UpgradeCity(Some(n)) => corner(TOPOLOGY.nodes[n]),
            Action::BuildRoad(Some(e)) => corner(TOPOLOGY.edges[e]),
            Action::Discard(cards) => json!({"cards": cards_json(&cards)}),
            Action::MoveRobber(hex) => json!({"hex": hex}),
            Action::Steal(victim) => json!({"victim_seat": victim}),
            Action::OfferTrade(give, get) => json!({"give": cards_json(&give), "get": cards_json(&get)}),
            Action::RespondTrade(accept) => json!({"accept": accept}),
            Action::ConfirmTrade(partner) => json!({"partner_seat": partner}),
            Action::PlayYearOfPlenty(first, second) => json!({"first": first, "second": second}),
            Action::PlayMonopoly(resource) => json!({"resource": resource}),
            Action::TradeWithBank(give, get) => json!({"give": give, "get": get}),
            _ => json!({}),
        }
    }
}

pub fn cards_json(cards: &Cards) -> Map<String, Value> {
    TRADABLE
        .iter()
        .chain([&Resource::Desert])
        .zip(cards)
        .filter(|&(_, &n)| n != 0)
        .map(|(r, &n)| (r.name().to_string(), json!(n)))
        .collect()
}

impl Game {
    /// Parses and applies a client's action (apply_action in actions.py).
    pub fn apply_json(&mut self, seat: usize, kind: &str, payload: &Value, chance: &mut dyn Chance) -> Result<()> {
        let action = Action::parse(kind, payload, self.players.len())?;
        self.apply(seat, &action, chance)
    }

    /// Applies an action for the player in `seat`. An accepted action adds one
    /// event to `events`; a refused one changes nothing and records nothing.
    pub fn apply(&mut self, seat: usize, action: &Action, chance: &mut dyn Chance) -> Result<()> {
        if seat >= self.players.len() {
            return Err(RuleError::UnknownPlayer);
        }
        let turn = self.turn_number;
        let outcome: Option<(Value, Option<Vec<usize>>)> = match *action {
            Action::RollDice => {
                self.roll_dice(seat, chance)?;
                Some((json!({"dice": self.dice}), None))
            }
            Action::EndTurn => self.end_turn(seat).map(|_| None)?,
            Action::BuildSettlement(node) => self.place_settlement(seat, node).map(|_| None)?,
            Action::BuildRoad(edge) => self.place_road(seat, edge).map(|_| None)?,
            Action::UpgradeCity(node) => self.upgrade_city(seat, node).map(|_| None)?,
            Action::Discard(cards) => self.discard(seat, &cards).map(|_| None)?,
            Action::MoveRobber(hex) => self.move_robber(seat, hex).map(|_| None)?,
            Action::Steal(victim) => {
                let stolen = self.steal(seat, victim, chance)?;
                // Only the thief and the victim learn which card changed hands
                let mut seen = vec![seat, victim];
                seen.sort_unstable();
                Some((json!({"resource": stolen}), Some(seen)))
            }
            Action::OfferTrade(give, get) => self.offer_trade(seat, &give, &get).map(|_| None)?,
            Action::RespondTrade(accept) => self.respond_trade(seat, accept).map(|_| None)?,
            Action::ConfirmTrade(partner) => self.confirm_trade(seat, partner).map(|_| None)?,
            Action::CancelTrade => self.cancel_trade(seat).map(|_| None)?,
            Action::BuyDevCard => {
                // The card stays secret from the others until it is played
                let card = self.buy_dev_card(seat)?;
                Some((json!({"card": card}), Some(vec![seat])))
            }
            Action::PlayKnight => self.play_knight(seat).map(|_| None)?,
            Action::PlayRoadBuilding => self.play_road_building(seat).map(|_| None)?,
            Action::PlayYearOfPlenty(first, second) => self.play_year_of_plenty(seat, first, second).map(|_| None)?,
            Action::PlayMonopoly(resource) => self.play_monopoly(seat, resource).map(|_| None)?,
            Action::TradeWithBank(give, get) => self.trade_with_bank(seat, give, get).map(|_| None)?,
        };
        let (outcome, visible_to) = match outcome {
            Some((o, v)) => (Some(o), v),
            None => (None, None),
        };
        self.events.push(Event {
            turn,
            seat,
            action: action.name().into(),
            payload: action.payload(),
            outcome,
            visible_to,
            auto: self.auto,
        });
        Ok(())
    }
}
