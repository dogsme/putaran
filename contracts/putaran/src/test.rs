#![cfg(test)]
extern crate std;
use super::*;
use soroban_sdk::{
    testutils::{Address as _, Ledger as _},
    token, vec, Address, Env, String,
};

struct Setup {
    env: Env,
    client: PutaranClient<'static>,
    token: Address,
    organizer: Address,
    members: Vec<Address>,
}

fn setup(member_count: u32, contribution: i128) -> (Setup, u64) {
    let env = Env::default();
    env.mock_all_auths();
    let contract_id = env.register(Putaran, ());
    let client = PutaranClient::new(&env, &contract_id);

    let admin = Address::generate(&env);
    let sac = env.register_stellar_asset_contract_v2(admin.clone());
    let token = sac.address();
    let asset = token::StellarAssetClient::new(&env, &token);

    let organizer = Address::generate(&env);
    let mut members = vec![&env];
    for _ in 0..member_count {
        let member = Address::generate(&env);
        asset.mint(&member, &(contribution * 10));
        members.push_back(member);
    }

    let id = client.create_circle(
        &organizer,
        &String::from_str(&env, "Arisan RT 05"),
        &token,
        &contribution,
        &members,
        &86_400,
    );
    (
        Setup {
            env,
            client,
            token,
            organizer,
            members,
        },
        id,
    )
}

fn balance(s: &Setup, who: &Address) -> i128 {
    token::Client::new(&s.env, &s.token).balance(who)
}

#[test]
fn full_round_pays_recipient_and_advances() {
    let (s, id) = setup(3, 100);
    let recipient = s.members.get(0).unwrap();
    let before = balance(&s, &recipient);

    for member in s.members.iter() {
        s.client.contribute(&id, &member);
    }

    // Recipient paid 100 in and received the 300 pot: net +200.
    assert_eq!(balance(&s, &recipient), before + 200);
    let circle = s.client.get_circle(&id);
    assert_eq!(circle.round, 1);
    assert_eq!(circle.paid_count, 0);
    assert!(!circle.finished);
    assert_eq!(
        s.client.current_recipient(&id),
        Some(s.members.get(1).unwrap())
    );
    let stats = s.client.get_stats();
    assert_eq!(stats.circles, 1);
    assert_eq!(stats.rounds_paid, 1);
    assert_eq!(stats.volume_paid, 300);
}

#[test]
fn whole_circle_completes_every_member_paid_once() {
    let (s, id) = setup(3, 100);
    let starts: std::vec::Vec<i128> = s.members.iter().map(|m| balance(&s, &m)).collect();
    for _round in 0..3 {
        for member in s.members.iter() {
            s.client.contribute(&id, &member);
        }
    }
    let circle = s.client.get_circle(&id);
    assert!(circle.finished);
    assert_eq!(s.client.current_recipient(&id), None);
    // Everyone contributed 300 total and received 300 once.
    for (i, member) in s.members.iter().enumerate() {
        assert_eq!(balance(&s, &member), starts[i]);
    }
    assert_eq!(s.client.get_stats().rounds_paid, 3);
}

#[test]
fn double_contribution_is_rejected() {
    let (s, id) = setup(2, 50);
    let member = s.members.get(0).unwrap();
    s.client.contribute(&id, &member);
    assert_eq!(
        s.client.try_contribute(&id, &member),
        Err(Ok(Error::AlreadyPaid))
    );
}

#[test]
fn non_member_cannot_contribute() {
    let (s, id) = setup(2, 50);
    let outsider = Address::generate(&s.env);
    token::StellarAssetClient::new(&s.env, &s.token).mint(&outsider, &1_000);
    assert_eq!(
        s.client.try_contribute(&id, &outsider),
        Err(Ok(Error::NotAMember))
    );
}

#[test]
fn expired_round_pays_what_was_collected() {
    let (s, id) = setup(3, 100);
    let recipient = s.members.get(0).unwrap();
    let payer = s.members.get(1).unwrap();
    s.client.contribute(&id, &payer);
    let before = balance(&s, &recipient);

    // Not expired yet.
    assert_eq!(
        s.client.try_settle_expired(&id),
        Err(Ok(Error::RoundNotExpired))
    );

    s.env.ledger().with_mut(|li| li.timestamp += 86_401);
    s.client.settle_expired(&id);

    // Only one of three paid, so the pot is 100, not 300.
    assert_eq!(balance(&s, &recipient), before + 100);
    let circle = s.client.get_circle(&id);
    assert_eq!(circle.round, 1);
    assert!(s.client.has_paid(&id, &0, &payer));
    assert!(!s.client.has_paid(&id, &0, &recipient));
}

#[test]
fn invalid_circles_are_rejected() {
    let env = Env::default();
    env.mock_all_auths();
    let contract_id = env.register(Putaran, ());
    let client = PutaranClient::new(&env, &contract_id);
    let organizer = Address::generate(&env);
    let token = Address::generate(&env);
    let a = Address::generate(&env);
    let b = Address::generate(&env);
    let name = String::from_str(&env, "Test");

    // One member is not a circle.
    assert_eq!(
        client.try_create_circle(&organizer, &name, &token, &100, &vec![&env, a.clone()], &86_400),
        Err(Ok(Error::InvalidMemberCount))
    );
    // Same member twice.
    assert_eq!(
        client.try_create_circle(
            &organizer,
            &name,
            &token,
            &100,
            &vec![&env, a.clone(), a.clone()],
            &86_400
        ),
        Err(Ok(Error::DuplicateMember))
    );
    // Zero contribution.
    assert_eq!(
        client.try_create_circle(
            &organizer,
            &name,
            &token,
            &0,
            &vec![&env, a.clone(), b.clone()],
            &86_400
        ),
        Err(Ok(Error::InvalidContribution))
    );
}

#[test]
fn cancel_only_before_money_moves() {
    let (s, id) = setup(2, 50);
    let member = s.members.get(0).unwrap();
    s.client.contribute(&id, &member);
    assert_eq!(
        s.client.try_cancel_circle(&id, &s.organizer),
        Err(Ok(Error::CircleAlreadyStarted))
    );

    let (s2, id2) = setup(2, 50);
    s2.client.cancel_circle(&id2, &s2.organizer);
    let circle = s2.client.get_circle(&id2);
    assert!(circle.finished && circle.cancelled);
}
