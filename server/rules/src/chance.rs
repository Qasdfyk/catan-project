//! Where the luck comes from.
//!
//! game.py swaps its `rng` for a recorded one when it replays a game. Here
//! the rules take the source as an argument: `Random` in a live game,
//! `Recorded` when the outcome is already known (a replay, or the
//! differential test, which hands over what Python rolled).

use std::collections::VecDeque;

use rand::Rng;
use rand::seq::IndexedRandom;

use crate::error::{Result, RuleError};
use crate::topology::Hex;
use crate::types::{Hand, Resource, TRADABLE};

/// Dice and steals: the chance inside the rules.
pub trait Chance {
    /// One die, from 1 to 6.
    fn die(&mut self) -> Result<i64>;
    /// A card taken at random from the victim's hand, which is not empty.
    fn steal(&mut self, hand: &Hand) -> Result<Resource>;
}

/// The choices made for a player who ran out of time (`Game::auto_finish_turn`).
pub trait Chooser {
    fn settlement(&mut self, options: &[usize]) -> Result<usize>;
    fn road(&mut self, options: &[usize]) -> Result<usize>;
    fn robber(&mut self, options: &[Hex]) -> Result<Hex>;
    fn victim(&mut self, options: &[usize]) -> Result<usize>;
    /// `count` cards out of `hand`, each card equally likely.
    fn discard(&mut self, hand: &Hand, count: i64) -> Result<Hand>;
}

/// Fair dice and uniform choices.
pub struct Random<R: Rng>(pub R);

fn pick<T: Copy>(rng: &mut impl Rng, options: &[T]) -> Result<T> {
    options.choose(rng).copied().ok_or_else(|| RuleError::Record("Nothing to choose from.".into()))
}

/// The cards of a hand laid out one by one, so every card is equally likely.
fn cards(hand: &Hand) -> Vec<usize> {
    hand.iter().enumerate().flat_map(|(slot, &n)| std::iter::repeat_n(slot, n.max(0) as usize)).collect()
}

impl<R: Rng> Chance for Random<R> {
    fn die(&mut self) -> Result<i64> {
        Ok(self.0.random_range(1..=6))
    }

    fn steal(&mut self, hand: &Hand) -> Result<Resource> {
        Ok(TRADABLE[pick(&mut self.0, &cards(hand))?])
    }
}

impl<R: Rng> Chooser for Random<R> {
    fn settlement(&mut self, options: &[usize]) -> Result<usize> {
        pick(&mut self.0, options)
    }

    fn road(&mut self, options: &[usize]) -> Result<usize> {
        pick(&mut self.0, options)
    }

    fn robber(&mut self, options: &[Hex]) -> Result<Hex> {
        pick(&mut self.0, options)
    }

    fn victim(&mut self, options: &[usize]) -> Result<usize> {
        pick(&mut self.0, options)
    }

    fn discard(&mut self, hand: &Hand, count: i64) -> Result<Hand> {
        let pool = cards(hand);
        let mut out = [0; 5];
        for &slot in pool.choose_multiple(&mut self.0, count.max(0) as usize) {
            out[slot] += 1;
        }
        Ok(out)
    }
}

/// One choice of an automatic turn, as the game record shows it.
#[derive(Debug, Clone, PartialEq)]
pub enum Choice {
    Settlement(usize),
    Road(usize),
    Robber(Hex),
    Victim(usize),
    Discard(Hand),
}

/// Outcomes known in advance, used up in order. Asking for one that is not
/// there, or choosing what the rules do not allow, is an error, so a replay
/// that does not fit the rules stops instead of drifting.
#[derive(Debug, Default)]
pub struct Recorded {
    pub dice: VecDeque<i64>,
    pub steals: VecDeque<Resource>,
    pub choices: VecDeque<Choice>,
}

impl Recorded {
    pub fn is_used_up(&self) -> bool {
        self.dice.is_empty() && self.steals.is_empty() && self.choices.is_empty()
    }

    fn next_choice(&mut self, what: &str) -> Result<Choice> {
        self.choices.pop_front().ok_or_else(|| RuleError::Record(format!("No recorded {what}.")))
    }
}

fn allowed<T: PartialEq + std::fmt::Debug>(choice: T, options: &[T]) -> Result<T> {
    if options.contains(&choice) {
        Ok(choice)
    } else {
        Err(RuleError::Record(format!("The recorded choice {choice:?} is not allowed here.")))
    }
}

impl Chance for Recorded {
    fn die(&mut self) -> Result<i64> {
        let value = self.dice.pop_front().ok_or_else(|| RuleError::Record("Rolls dice but records no dice.".into()))?;
        if !(1..=6).contains(&value) {
            return Err(RuleError::Record(format!("Records an impossible die {value}.")));
        }
        Ok(value)
    }

    fn steal(&mut self, hand: &Hand) -> Result<Resource> {
        let resource = self.steals.pop_front().ok_or_else(|| RuleError::Record("Steals but records no card.".into()))?;
        match resource.card() {
            Some(slot) if hand[slot] > 0 => Ok(resource),
            _ => Err(RuleError::Record(format!("Steals '{resource}', which the victim did not have."))),
        }
    }
}

impl Chooser for Recorded {
    fn settlement(&mut self, options: &[usize]) -> Result<usize> {
        match self.next_choice("settlement")? {
            Choice::Settlement(n) => allowed(n, options),
            other => Err(RuleError::Record(format!("Expected a settlement, the record has {other:?}."))),
        }
    }

    fn road(&mut self, options: &[usize]) -> Result<usize> {
        match self.next_choice("road")? {
            Choice::Road(e) => allowed(e, options),
            other => Err(RuleError::Record(format!("Expected a road, the record has {other:?}."))),
        }
    }

    fn robber(&mut self, options: &[Hex]) -> Result<Hex> {
        match self.next_choice("robber move")? {
            Choice::Robber(h) => allowed(h, options),
            other => Err(RuleError::Record(format!("Expected a robber move, the record has {other:?}."))),
        }
    }

    fn victim(&mut self, options: &[usize]) -> Result<usize> {
        match self.next_choice("victim")? {
            Choice::Victim(s) => allowed(s, options),
            other => Err(RuleError::Record(format!("Expected a victim, the record has {other:?}."))),
        }
    }

    fn discard(&mut self, _hand: &Hand, _count: i64) -> Result<Hand> {
        // The rules check the cards themselves, as for a player's own discard
        match self.next_choice("discard")? {
            Choice::Discard(cards) => Ok(cards),
            other => Err(RuleError::Record(format!("Expected a discard, the record has {other:?}."))),
        }
    }
}
