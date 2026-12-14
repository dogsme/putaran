// Deploys the Putaran WASM to Stellar testnet with a fresh Friendbot-funded
// deployer. Usage: WASM=path/to/putaran.wasm DEPLOYER_OUT=/path/outside/repo.json
// node deploy-testnet.mjs
import * as StellarSdk from '@stellar/stellar-sdk';
import { readFileSync, writeFileSync } from 'node:fs';
import { createHash } from 'node:crypto';

const WASM = process.env.WASM || 'target/wasm32v1-none/release/putaran.wasm';
const OUT = process.env.DEPLOYER_OUT || '/tmp/putaran-deployer.json';
const rpc = new StellarSdk.rpc.Server('https://soroban-testnet.stellar.org');
const deployer = StellarSdk.Keypair.random();

const fb = await fetch('https://friendbot.stellar.org/?addr=' + deployer.publicKey());
if (!fb.ok) throw new Error('friendbot ' + fb.status);
console.log('deployer funded', deployer.publicKey());

async function send(op, label) {
  const account = await rpc.getAccount(deployer.publicKey());
  let tx = new StellarSdk.TransactionBuilder(account, {
    fee: '10000000', networkPassphrase: StellarSdk.Networks.TESTNET,
  }).addOperation(op).setTimeout(180).build();
  const sim = await rpc.simulateTransaction(tx);
  if (StellarSdk.rpc.Api.isSimulationError(sim)) throw new Error(label + ': ' + sim.error);
  tx = StellarSdk.rpc.assembleTransaction(tx, sim).build();
  tx.sign(deployer);
  const sent = await rpc.sendTransaction(tx);
  if (sent.status === 'ERROR') throw new Error(label + ' send: ' + JSON.stringify(sent.errorResult));
  let got = await rpc.getTransaction(sent.hash);
  for (let i = 0; i < 60 && got.status === 'NOT_FOUND'; i++) {
    await new Promise(r => setTimeout(r, 2000));
    got = await rpc.getTransaction(sent.hash);
  }
  if (got.status !== 'SUCCESS') throw new Error(label + ' tx ' + sent.hash + ' -> ' + got.status);
  console.log(label, sent.hash);
  return { hash: sent.hash, returnValue: got.returnValue };
}

const wasm = readFileSync(WASM);
const upload = await send(
  StellarSdk.Operation.uploadContractWasm({ wasm }),
  'upload_wasm',
);
const wasmHash = Buffer.from(StellarSdk.scValToNative(upload.returnValue)).toString('hex');
console.log('wasm hash', wasmHash, 'sha256 check', createHash('sha256').update(wasm).digest('hex'));

const salt = createHash('sha256').update('putaran-full-orbit-2026').digest();
const create = await send(
  StellarSdk.Operation.createCustomContract({
    address: StellarSdk.Address.fromString(deployer.publicKey()),
    wasmHash: Buffer.from(wasmHash, 'hex'),
    salt,
  }),
  'create_contract',
);
const contractId = StellarSdk.Address.fromScVal(create.returnValue).toString();
console.log(JSON.stringify({
  contractId,
  deployer: deployer.publicKey(),
  wasmHash,
  uploadTx: upload.hash,
  createTx: create.hash,
}, null, 2));
writeFileSync(OUT, JSON.stringify({
  note: 'Putaran testnet deployer. No real value.',
  contractId,
  deployerPublicKey: deployer.publicKey(),
  deployerSecret: deployer.secret(),
}, null, 2));
