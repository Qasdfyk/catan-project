//! The small vocabularies of the game, spelled in JSON exactly as game.py spells them.

use std::fmt;

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Resource {
    Wood,
    Brick,
    Sheep,
    Wheat,
    Ore,
    Desert,
}

/// The five that are cards; the desert only names a tile.
pub const TRADABLE: [Resource; 5] = [Resource::Wood, Resource::Brick, Resource::Sheep, Resource::Wheat, Resource::Ore];

impl Resource {
    pub fn name(self) -> &'static str {
        match self {
            Resource::Wood => "wood",
            Resource::Brick => "brick",
            Resource::Sheep => "sheep",
            Resource::Wheat => "wheat",
            Resource::Ore => "ore",
            Resource::Desert => "desert",
        }
    }

    pub fn parse(name: &str) -> Option<Resource> {
        match name {
            "wood" => Some(Resource::Wood),
            "brick" => Some(Resource::Brick),
            "sheep" => Some(Resource::Sheep),
            "wheat" => Some(Resource::Wheat),
            "ore" => Some(Resource::Ore),
            "desert" => Some(Resource::Desert),
            _ => None,
        }
    }

    /// The slot in a hand. The desert has none.
    pub fn card(self) -> Option<usize> {
        TRADABLE.iter().position(|&r| r == self)
    }
}

impl fmt::Display for Resource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// Cards by resource, in the order of TRADABLE.
pub type Hand = [i64; 5];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Color {
    Red,
    Blue,
    White,
    Orange,
}

pub const COLORS: [Color; 4] = [Color::Red, Color::Blue, Color::White, Color::Orange];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DevCard {
    Knight,
    VictoryPoint,
    RoadBuilding,
    YearOfPlenty,
    Monopoly,
}

impl DevCard {
    pub fn name(self) -> &'static str {
        match self {
            DevCard::Knight => "knight",
            DevCard::VictoryPoint => "victory_point",
            DevCard::RoadBuilding => "road_building",
            DevCard::YearOfPlenty => "year_of_plenty",
            DevCard::Monopoly => "monopoly",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Setup,
    RollDice,
    Discard,
    MoveRobber,
    Steal,
    RoadBuilding,
    MainPhase,
}

impl Phase {
    /// What a player is told when an action does not fit the phase.
    pub fn error(self) -> &'static str {
        match self {
            Phase::Setup => "Finish the setup phase first.",
            Phase::RollDice => "You must roll the dice first.",
            Phase::Discard => "Waiting for players to discard.",
            Phase::MoveRobber => "You must move the robber first.",
            Phase::Steal => "You must choose a player to steal from.",
            Phase::RoadBuilding => "Place your free roads first.",
            Phase::MainPhase => "You have already rolled the dice.",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PortType {
    #[serde(rename = "3:1")]
    Generic,
    #[serde(rename = "wood_2:1")]
    Wood,
    #[serde(rename = "brick_2:1")]
    Brick,
    #[serde(rename = "sheep_2:1")]
    Sheep,
    #[serde(rename = "wheat_2:1")]
    Wheat,
    #[serde(rename = "ore_2:1")]
    Ore,
}

impl PortType {
    /// The resource a 2:1 port takes, None for 3:1.
    pub fn resource(self) -> Option<Resource> {
        match self {
            PortType::Generic => None,
            PortType::Wood => Some(Resource::Wood),
            PortType::Brick => Some(Resource::Brick),
            PortType::Sheep => Some(Resource::Sheep),
            PortType::Wheat => Some(Resource::Wheat),
            PortType::Ore => Some(Resource::Ore),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BuildingType {
    Settlement,
    City,
}
