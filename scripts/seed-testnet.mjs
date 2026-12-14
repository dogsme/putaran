// Seeds a real demo circle on Stellar testnet so judges land on live state:
// 3 funded members, circle #0, round 1 fully paid and paid out, round 2
// partly paid. Usage: CONTRACT_ID=C... ORGANIZER_SECRET=S... node seed-testnet.mjs
// Member secrets are written to SEED_KEYS_OUT (outside the repo), never committed.
import * as StellarSdk from '@stellar/stellar-sdk';
import { writeFileSync } from 'node:fs';

const CONTRACT_ID = process.env.CONTRACT_ID;
const ORGANIZER_SECRET = process.env.ORGANIZER_SECRET;
const KEYS_OUT = process.env.SEED_KEYS_OUT || '/tmp/putaran-seed-keys.json';
if (!CONTRACT_ID || !ORGANIZER_SECRET) throw new Error('CONTRACT_ID and ORGANIZER_SECRET required');

const NATIVE = 'CDLZFC3SYJYDZT7K67VZ75HPJVIEUVNIXF47ZG2FB2RMQQVU2HHGCYSC';
const rpc = new StellarSdk.rpc.Server('https://soroban-testnet.stellar.org');
const contract = new StellarSdk.Contract(CONTRACT_ID);
const organizer = StellarSdk.Keypair.fromSecret(ORGANIZER_SECRET);
const addr = (a) => StellarSdk.nativeToScVal(a, { type: 'address' });
const u64 = (n) => StellarSdk.nativeToScVal(BigInt(n), { type: 'u64' });

async function send(signer, method, args) {
  const account = await rpc.getAccount(signer.publicKey());
  let tx = new StellarSdk.TransactionBuilder(account, {
    fee: '1000000', networkPassphrase: StellarSdk.Networks.TESTNET,
  }).addOperation(contract.call(method, ...args)).setTimeout(120).build();
  const sim = await rpc.simulateTransaction(tx);
  if (StellarSdk.rpc.Api.isSimulationError(sim)) throw new Error(method + ': ' + sim.error);
  tx = StellarSdk.rpc.assembleTransaction(tx, sim).build();
  tx.sign(signer);
  const sent = await rpc.sendTransaction(tx);
  if (sent.status === 'ERROR') throw new Error(method + ' send: ' + JSON.stringify(sent.errorResult));
  let got = await rpc.getTransaction(sent.hash);
  for (let i = 0; i < 40 && got.status === 'NOT_FOUND'; i++) {
    await new Promise(r => setTimeout(r, 2000));
    got = await rpc.getTransaction(sent.hash);
  }
  if (got.status !== 'SUCCESS') throw new Error(method + ' tx ' + sent.hash + ' -> ' + got.status);
  let retval = null;
  try { retval = StellarSdk.scValToNative(got.returnValue); } catch { /* void */ }
  console.log(method, sent.hash, retval !== null ? '-> ' + retval : '');
  return { hash: sent.hash, retval };
}

const members = [0, 1, 2].map(() => StellarSdk.Keypair.random());
for (const m of members) {
  const res = await fetch('https://friendbot.stellar.org/?addr=' + m.publicKey());
  if (!res.ok) throw new Error('friendbot ' + res.status);
  console.log('funded member', m.publicKey());
}
writeFileSync(KEYS_OUT, JSON.stringify({
  note: 'Testnet demo member keys for Putaran circle seed. No real value.',
  members: members.map(m => ({ publicKey: m.publicKey(), secret: m.secret() })),
}, null, 2));

const contribution = 100_000_000n; // 10 XLM in stroops
const created = await send(organizer, 'create_circle', [
  addr(organizer.publicKey()),
  StellarSdk.nativeToScVal('Arisan RT 05', { type: 'string' }),
  addr(NATIVE),
  StellarSdk.nativeToScVal(contribution, { type: 'i128' }),
  StellarSdk.xdr.ScVal.scvVec(members.map(m => addr(m.publicKey()))),
  u64(604800), // 7 day rounds
]);
const circleId = Number(created.retval);
const hashes = { create_circle: created.hash, round1: [], round2: [] };
for (const m of members) {
  const r = await send(m, 'contribute', [u64(circleId), addr(m.publicKey())]);
  hashes.round1.push(r.hash);
}
// Round 2: two of three pay, leaving live waiting state for the landing page.
for (const m of members.slice(0, 2)) {
  const r = await send(m, 'contribute', [u64(circleId), addr(m.publicKey())]);
  hashes.round2.push(r.hash);
}
console.log(JSON.stringify({
  contractId: CONTRACT_ID,
  organizer: organizer.publicKey(),
  circleId,
  members: members.map(m => m.publicKey()),
  contributionXlm: 10,
  roundSeconds: 604800,
  hashes,
}, null, 2));
