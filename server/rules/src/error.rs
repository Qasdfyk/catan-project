//! Why an action was refused. The messages are game.py's, word for word,
//! because players read them and the differential test compares them.
//!
//! An enum and not a String: the legal-move lists try every corner and side
//! and most of them fail, so a refusal must cost nothing until someone
//! actually prints it.

use thiserror::Error;

use crate::types::{Phase, Resource};

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum RuleError {
    // Turn and phase
    #[error("The game is over.")]
    GameOver,
    #[error("It is not your turn.")]
    NotYourTurn,
    #[error("{}", .0.error())]
    WrongPhase(Phase),
    #[error("Cannot roll dice in this phase.")]
    CannotRoll,

    // The robber
    #[error("There is nothing to discard right now.")]
    NothingToDiscard,
    #[error("You do not have to discard.")]
    NoDiscardOwed,
    #[error("Cannot discard a negative amount of cards.")]
    NegativeDiscard,
    #[error("You must discard exactly {0} cards.")]
    DiscardExactly(i64),
    #[error("You do not have those cards.")]
    MissingCards,
    #[error("Robber must be moved to a new location.")]
    RobberMustMove,
    #[error("Invalid hex coordinates.")]
    InvalidHex,
    #[error("The friendly robber leaves players with 2 points or fewer alone.")]
    FriendlyRobber,
    #[error("Cannot steal from yourself.")]
    StealFromYourself,
    #[error("Victim has no building on the robber hex.")]
    VictimNotOnRobber,
    #[error("Victim has no resources to steal.")]
    VictimHasNoCards,

    // Building
    #[error("You must place a settlement first in the setup phase.")]
    SettlementFirst,
    #[error("You must place a road to finish your setup turn.")]
    RoadFirst,
    #[error("This edge is not on the board.")]
    EdgeOffBoard,
    #[error("This edge is already occupied.")]
    EdgeOccupied,
    #[error("You have no roads left (limit 15).")]
    NoRoadsLeft,
    #[error("The road must touch the settlement you just placed.")]
    RoadAwayFromSettlement,
    #[error("Road must be connected to your existing network.")]
    RoadNotConnected,
    #[error("Insufficient resources for a road.")]
    RoadCost,
    #[error("This intersection is not on the board.")]
    NodeOffBoard,
    #[error("This intersection is already occupied.")]
    NodeOccupied,
    #[error("Distance Rule: Cannot build next to another settlement.")]
    DistanceRule,
    #[error("You have no settlements left (limit 5).")]
    NoSettlementsLeft,
    #[error("Settlement must be connected to your road.")]
    SettlementNotConnected,
    #[error("Insufficient resources for a settlement.")]
    SettlementCost,
    #[error("No settlement at this location.")]
    NoSettlementHere,
    #[error("You can only upgrade your own settlements.")]
    NotYourSettlement,
    #[error("This is already a city.")]
    AlreadyCity,
    #[error("You have no cities left (limit 4).")]
    NoCitiesLeft,
    #[error("Insufficient resources for a city.")]
    CityCost,

    // Trade
    #[error("That resource cannot be traded.")]
    NotTradable,
    #[error("You must trade for a different resource.")]
    SameResource,
    #[error("Not enough {0}. Need {1} (Rate {1}:1).")]
    BankRate(Resource, i64),
    #[error("The bank has no {0} left.")]
    BankHasNone(Resource),
    #[error("A trade needs cards on both sides.")]
    OneSidedTrade,
    #[error("Cannot trade a negative amount of cards.")]
    NegativeTrade,
    #[error("You cannot ask for the resource you are giving.")]
    SameOnBothSides,
    #[error("There is no trade offer.")]
    NoOffer,
    #[error("You cannot answer your own offer.")]
    OwnOffer,
    #[error("You do not have the cards for this trade.")]
    CannotAffordOffer,
    #[error("That player has not accepted the offer.")]
    NotAccepted,
    #[error("The cards for this trade are no longer available.")]
    OfferStale,
    #[error("You have no open offer.")]
    NoOpenOffer,

    // Development cards
    #[error("There are no development cards left.")]
    DeckEmpty,
    #[error("Insufficient resources for a development card.")]
    DevCardCost,
    #[error("You have already played a development card this turn.")]
    AlreadyPlayedCard,
    #[error("You cannot play a card in the turn you bought it.")]
    CardTooNew,
    #[error("You do not have that card.")]
    NoSuchCard,
    #[error("You have nowhere to build a road.")]
    NowhereToBuild,
    #[error("That resource cannot be taken.")]
    NotTakeable,
    #[error("The bank does not have those cards.")]
    BankShort,

    // Parsing what a client sent (actions.py)
    #[error("Unknown action.")]
    UnknownAction,
    #[error("Invalid position.")]
    InvalidPosition,
    #[error("Unknown resource.")]
    UnknownResource,
    #[error("Invalid cards.")]
    InvalidCards,
    #[error("Unknown player.")]
    UnknownPlayer,

    // Creating a game
    #[error("Game requires 2 to 4 players.")]
    PlayerCount,
    #[error("The first player must sit at the table.")]
    FirstSeat,

    /// A replayed outcome that does not fit, or a broken saved state.
    #[error("{0}")]
    Record(String),
}

pub type Result<T, E = RuleError> = std::result::Result<T, E>;
