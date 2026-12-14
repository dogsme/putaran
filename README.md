# Putaran

Arisan escrow on Stellar. The treasurer is a contract now.

Arisan (rotating savings, ROSCA) is how millions of people in Indonesia
already save together. It runs on trust in one treasurer holding everyone's
money and a group chat full of transfer screenshots. Putaran keeps the
circle and removes the holder: members contribute each round into a Soroban
contract, and the round recipient is paid in the same transaction the last
member pays. If the round deadline passes with members missing, anyone can
settle the round. The recipient gets what was collected and the shortfall
stays on the record.

Built for Stellar Hacks: Full Orbit. Testnet only, no real money.

## Live on testnet

- App: https://dogsme.github.io/putaran/
- Contract: `CDMMFVQDHJ253SVI35RQH3RFH7CKPIKKC6YZOXBTRYAYKEBH4VE4KGAQ`
- Explorer: https://stellar.expert/explorer/testnet/contract/CDMMFVQDHJ253SVI35RQH3RFH7CKPIKKC6YZOXBTRYAYKEBH4VE4KGAQ
- Demo circle #0 "Arisan RT 05": 3 members, 10 XLM per round, 7 day rounds.
  Round 1 paid out in full (30 XLM pot). Round 2 is left at 2 of 3 paid so
  the app shows live waiting state. All transaction hashes are in
  `deployment.json`. Demo members are generated testnet wallets, labelled
  as such in the app.

The landing page numbers (circles opened, rounds paid, volume) are read
from the contract's `get_stats` on every load. Nothing is typed in by hand.

## How to run

One command starts the demo:

```sh
python3 -m http.server 8000 --directory web
```

Then open http://localhost:8000. The page talks to Stellar testnet
directly. Create a testnet wallet in the app (funded by Friendbot), or
connect Freighter set to testnet. No environment variables, no secrets.

Contract tests:

```sh
cargo test
```

Build the WASM:

```sh
stellar contract build
```

Redeploy and reseed on testnet (fresh Friendbot-funded accounts, free):

```sh
cd scripts && npm install
WASM=../target/wasm32v1-none/release/putaran.wasm node deploy-testnet.mjs
CONTRACT_ID=C... ORGANIZER_SECRET=S... node seed-testnet.mjs
```

## How a circle works

1. The organizer opens a circle: member list in payout order, contribution
   per round, round length. After that the organizer has no special power
   over the money.
2. Every member contributes each round, including the round recipient.
   Only listed members can pay, once per round, exactly the set amount.
   Who has paid is public in real time.
3. The last contribution releases the pot to the recipient in the same
   transaction. After the deadline, anyone can call `settle_expired` and
   the recipient receives what was collected.

Cancelling is only possible before the first contribution. There is no
withdraw function and no admin key. The contract is token-agnostic: the
demo runs in native XLM through its Stellar Asset Contract, and a
stablecoin circle needs no code change.

What the contract cannot do: make a member pay. It makes not paying
visible and bounded, the same trust question offline arisan already asks
you to answer when you pick members.

## Layout

- `contracts/putaran/src/lib.rs` - the Soroban contract and its rules
- `contracts/putaran/src/test.rs` - 7 tests: full payout, whole circle,
  double pay, non-member, expired settle, invalid circles, cancel rules
- `web/index.html` - landing page and app, one static file, Stellar SDK
  from CDN, no build step
- `scripts/` - testnet deploy and seed scripts
- `deployment.json` - contract ID and every demo transaction hash
- `FACTS.md` - hackathon rules as verified, and what we never claim

## Status and limits

Working on testnet end to end: create, contribute, automatic payout,
expired settle, live stats. Not audited. No mainnet deployment. No
join-by-invite flow yet; the organizer enters member addresses directly.
Payout order is fixed at creation; a drawn order is on the roadmap.

Roadmap: stablecoin circles (USDC), invite links, drawn payout order,
late-member reputation across circles, mainnet after an audit.

## License

MIT
