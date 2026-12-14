#![no_std]
//! Putaran: arisan (rotating savings) escrow on Soroban.
//!
//! A circle has a fixed member list and a fixed payout order: round `r`
//! pays `members[r]`. Every member, including the round recipient,
//! contributes the same amount each round. Contributions sit in this
//! contract, never with a treasurer. When the last member pays, the pot
//! moves to the recipient in the same transaction. If the round deadline
//! passes with members missing, anyone can settle the round: the
//! recipient receives what was actually collected and the shortfall stays
//! visible on-chain. Nobody can quietly hold, skim, or divert the pot.

use soroban_sdk::{
    contract, contracterror, contractevent, contractimpl, contracttype, token, Address, Env,
    String, Vec,
};

const MAX_MEMBERS: u32 = 50;
const MIN_ROUND_SECONDS: u64 = 60;
const DAY_LEDGERS: u32 = 17_280;
const TTL_THRESHOLD: u32 = 30 * DAY_LEDGERS;
const TTL_EXTEND: u32 = 90 * DAY_LEDGERS;

#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq, PartialOrd, Ord)]
#[repr(u32)]
pub enum Error {
    CircleNotFound = 1,
    InvalidMemberCount = 2,
    DuplicateMember = 3,
    InvalidContribution = 4,
    InvalidRoundLength = 5,
    NotAMember = 6,
    AlreadyPaid = 7,
    CircleFinished = 8,
    RoundNotExpired = 9,
    NotOrganizer = 10,
    CircleAlreadyStarted = 11,
    InvalidName = 12,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Circle {
    pub name: String,
    pub organizer: Address,
    pub token: Address,
    /// Contribution per member per round, in the token's smallest unit.
    pub contribution: i128,
    /// Payout order. Round r pays members[r].
    pub members: Vec<Address>,
    /// Current round, 0-based. Equals members.len() when finished.
    pub round: u32,
    pub round_started: u64,
    pub round_seconds: u64,
    pub paid_count: u32,
    pub finished: bool,
    pub cancelled: bool,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Stats {
    pub circles: u64,
    pub rounds_paid: u64,
    /// Total paid out to recipients, in token smallest units.
    pub volume_paid: i128,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CircleCreated {
    #[topic]
    pub circle_id: u64,
    pub members: u32,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ContributionPaid {
    #[topic]
    pub circle_id: u64,
    #[topic]
    pub round: u32,
    pub member: Address,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RoundPaidOut {
    #[topic]
    pub round: u32,
    pub recipient: Address,
    pub pot: i128,
}

#[contractevent]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CircleCancelled {
    #[topic]
    pub circle_id: u64,
}

#[contracttype]
#[derive(Clone)]
enum DataKey {
    NextId,
    Stats,
    Circle(u64),
    Paid(u64, u32, Address),
}

#[contract]
pub struct Putaran;

#[contractimpl]
impl Putaran {
    /// Create a circle. The organizer only sets the terms; the contract
    /// holds every contribution from the first round on.
    pub fn create_circle(
        env: Env,
        organizer: Address,
        name: String,
        token: Address,
        contribution: i128,
        members: Vec<Address>,
        round_seconds: u64,
    ) -> Result<u64, Error> {
        organizer.require_auth();
        if name.len() == 0 || name.len() > 64 {
            return Err(Error::InvalidName);
        }
        let count = members.len();
        if !(2..=MAX_MEMBERS).contains(&count) {
            return Err(Error::InvalidMemberCount);
        }
        if contribution <= 0 {
            return Err(Error::InvalidContribution);
        }
        if round_seconds < MIN_ROUND_SECONDS {
            return Err(Error::InvalidRoundLength);
        }
        for i in 0..count {
            for j in (i + 1)..count {
                if members.get(i).unwrap() == members.get(j).unwrap() {
                    return Err(Error::DuplicateMember);
                }
            }
        }

        let id: u64 = env.storage().instance().get(&DataKey::NextId).unwrap_or(0);
        let circle = Circle {
            name,
            organizer,
            token,
            contribution,
            members,
            round: 0,
            round_started: env.ledger().timestamp(),
            round_seconds,
            paid_count: 0,
            finished: false,
            cancelled: false,
        };
        env.storage().persistent().set(&DataKey::Circle(id), &circle);
        env.storage()
            .persistent()
            .extend_ttl(&DataKey::Circle(id), TTL_THRESHOLD, TTL_EXTEND);
        env.storage().instance().set(&DataKey::NextId, &(id + 1));

        let mut stats = Self::get_stats(env.clone());
        stats.circles += 1;
        env.storage().instance().set(&DataKey::Stats, &stats);
        env.storage()
            .instance()
            .extend_ttl(TTL_THRESHOLD, TTL_EXTEND);

        CircleCreated { circle_id: id, members: count }.publish(&env);
        Ok(id)
    }

    /// Pay this round's contribution. The last payment releases the pot
    /// to the round recipient in the same transaction.
    pub fn contribute(env: Env, circle_id: u64, member: Address) -> Result<(), Error> {
        member.require_auth();
        let mut circle = Self::load(&env, circle_id)?;
        if circle.finished {
            return Err(Error::CircleFinished);
        }
        if !circle.members.contains(&member) {
            return Err(Error::NotAMember);
        }
        let paid_key = DataKey::Paid(circle_id, circle.round, member.clone());
        if env.storage().persistent().has(&paid_key) {
            return Err(Error::AlreadyPaid);
        }

        let token_client = token::Client::new(&env, &circle.token);
        token_client.transfer(
            &member,
            &env.current_contract_address(),
            &circle.contribution,
        );

        env.storage().persistent().set(&paid_key, &true);
        env.storage()
            .persistent()
            .extend_ttl(&paid_key, TTL_THRESHOLD, TTL_EXTEND);
        circle.paid_count += 1;
        ContributionPaid {
            circle_id,
            round: circle.round,
            member,
        }
        .publish(&env);

        if circle.paid_count == circle.members.len() {
            let pot = circle.contribution * circle.members.len() as i128;
            Self::pay_out(&env, &mut circle, pot);
        }
        Self::save(&env, circle_id, &circle);
        Ok(())
    }

    /// Settle a round whose deadline passed. The recipient gets what was
    /// collected; missing members are visible through `has_paid`. Anyone
    /// may call this, so a round can never be held hostage.
    pub fn settle_expired(env: Env, circle_id: u64) -> Result<(), Error> {
        let mut circle = Self::load(&env, circle_id)?;
        if circle.finished {
            return Err(Error::CircleFinished);
        }
        if env.ledger().timestamp() < circle.round_started + circle.round_seconds {
            return Err(Error::RoundNotExpired);
        }
        let pot = circle.contribution * circle.paid_count as i128;
        Self::pay_out(&env, &mut circle, pot);
        Self::save(&env, circle_id, &circle);
        Ok(())
    }

    /// Cancel before the first contribution. After money moves, the only
    /// way out is through the rounds themselves.
    pub fn cancel_circle(env: Env, circle_id: u64, organizer: Address) -> Result<(), Error> {
        organizer.require_auth();
        let mut circle = Self::load(&env, circle_id)?;
        if circle.organizer != organizer {
            return Err(Error::NotOrganizer);
        }
        if circle.round != 0 || circle.paid_count != 0 || circle.finished {
            return Err(Error::CircleAlreadyStarted);
        }
        circle.finished = true;
        circle.cancelled = true;
        Self::save(&env, circle_id, &circle);
        CircleCancelled { circle_id }.publish(&env);
        Ok(())
    }

    pub fn get_circle(env: Env, circle_id: u64) -> Result<Circle, Error> {
        Self::load(&env, circle_id)
    }

    pub fn get_stats(env: Env) -> Stats {
        env.storage()
            .instance()
            .get(&DataKey::Stats)
            .unwrap_or(Stats {
                circles: 0,
                rounds_paid: 0,
                volume_paid: 0,
            })
    }

    pub fn has_paid(env: Env, circle_id: u64, round: u32, member: Address) -> bool {
        env.storage()
            .persistent()
            .has(&DataKey::Paid(circle_id, round, member))
    }

    /// Who receives the current round's pot. None once finished.
    pub fn current_recipient(env: Env, circle_id: u64) -> Result<Option<Address>, Error> {
        let circle = Self::load(&env, circle_id)?;
        if circle.finished {
            return Ok(None);
        }
        Ok(circle.members.get(circle.round))
    }
}

impl Putaran {
    fn load(env: &Env, circle_id: u64) -> Result<Circle, Error> {
        env.storage()
            .persistent()
            .get(&DataKey::Circle(circle_id))
            .ok_or(Error::CircleNotFound)
    }

    fn save(env: &Env, circle_id: u64, circle: &Circle) {
        env.storage()
            .persistent()
            .set(&DataKey::Circle(circle_id), circle);
        env.storage()
            .persistent()
            .extend_ttl(&DataKey::Circle(circle_id), TTL_THRESHOLD, TTL_EXTEND);
    }

    /// Move the pot to the round recipient and advance the circle.
    fn pay_out(env: &Env, circle: &mut Circle, pot: i128) {
        let recipient = circle.members.get(circle.round).unwrap();
        if pot > 0 {
            let token_client = token::Client::new(env, &circle.token);
            token_client.transfer(&env.current_contract_address(), &recipient, &pot);
            let mut stats = Self::get_stats(env.clone());
            stats.rounds_paid += 1;
            stats.volume_paid += pot;
            env.storage().instance().set(&DataKey::Stats, &stats);
        }
        RoundPaidOut {
            round: circle.round,
            recipient,
            pot,
        }
        .publish(env);
        circle.round += 1;
        circle.paid_count = 0;
        circle.round_started = env.ledger().timestamp();
        if circle.round == circle.members.len() {
            circle.finished = true;
        }
    }
}

#[cfg(test)]
mod test;
