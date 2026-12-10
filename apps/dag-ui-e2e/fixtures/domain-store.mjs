/**
 * A confidentiality domain's store, written as oneharness's own `Domain::init` and
 * `DomainStore::put` write one, so the read API unseals what a journey seals here
 * through the engine's real reader and nothing stands in for it.
 *
 * The layout and the record format are oneharness's (`io/confidentiality.rs`): a
 * root and its `history/` directory owner-only, a 32-byte key file owner-only, and
 * each object a file of lines `[nonce, ciphertext]` — both JSON arrays of bytes —
 * sealed with XChaCha20-Poly1305 under the domain key, the object's reference
 * `<domain>:<kind>/<name>` as associated data. Node ships the IETF ChaCha20-Poly1305
 * but not its extended-nonce form, so the HChaCha20 subkey step is done here: the
 * construction of draft-irtf-cfrg-xchacha, nothing of this repository's own.
 */
import { createCipheriv, randomBytes } from "node:crypto";
import { chmodSync, mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const SIGMA = [0x61707865, 0x3320646e, 0x79622d32, 0x6b206574];

const rotl = (value, bits) => ((value << bits) | (value >>> (32 - bits))) >>> 0;

function quarter(state, a, b, c, d) {
  state[a] = (state[a] + state[b]) >>> 0;
  state[d] = rotl(state[d] ^ state[a], 16);
  state[c] = (state[c] + state[d]) >>> 0;
  state[b] = rotl(state[b] ^ state[c], 12);
  state[a] = (state[a] + state[b]) >>> 0;
  state[d] = rotl(state[d] ^ state[a], 8);
  state[c] = (state[c] + state[d]) >>> 0;
  state[b] = rotl(state[b] ^ state[c], 7);
}

/** HChaCha20: the 32-byte subkey of `key` for the first 16 bytes of a nonce. */
function hchacha20(key, nonce16) {
  const state = new Uint32Array(16);
  state.set(SIGMA, 0);
  for (let word = 0; word < 8; word += 1)
    state[4 + word] = key.readUInt32LE(4 * word);
  for (let word = 0; word < 4; word += 1)
    state[12 + word] = nonce16.readUInt32LE(4 * word);
  for (let round = 0; round < 10; round += 1) {
    quarter(state, 0, 4, 8, 12);
    quarter(state, 1, 5, 9, 13);
    quarter(state, 2, 6, 10, 14);
    quarter(state, 3, 7, 11, 15);
    quarter(state, 0, 5, 10, 15);
    quarter(state, 1, 6, 11, 12);
    quarter(state, 2, 7, 8, 13);
    quarter(state, 3, 4, 9, 14);
  }
  const out = Buffer.alloc(32);
  for (let word = 0; word < 4; word += 1) {
    out.writeUInt32LE(state[word], 4 * word);
    out.writeUInt32LE(state[12 + word], 16 + 4 * word);
  }
  return out;
}

/** XChaCha20-Poly1305 of `plaintext` under `key`, `nonce` 24 bytes: ciphertext ‖ tag. */
function seal(key, nonce, plaintext, aad) {
  const iv = Buffer.concat([Buffer.alloc(4), nonce.subarray(16, 24)]);
  const cipher = createCipheriv(
    "chacha20-poly1305",
    hchacha20(key, nonce.subarray(0, 16)),
    iv,
    { authTagLength: 16 },
  );
  cipher.setAAD(aad, { plaintextLength: plaintext.length });
  return Buffer.concat([
    cipher.update(plaintext),
    cipher.final(),
    cipher.getAuthTag(),
  ]);
}

/**
 * Initialise the domain `name` at `root` with a fresh key written to `keyFile`,
 * and the oneharness configuration declaring it at `configFile`. Returns a store
 * that seals objects into it, and the key as the hex the view's form takes.
 */
export function initDomain({ name, root, keyFile, configFile }) {
  mkdirSync(join(root, "history"), { recursive: true, mode: 0o700 });
  chmodSync(root, 0o700);
  chmodSync(join(root, "history"), 0o700);
  const key = randomBytes(32);
  writeFileSync(keyFile, key, { mode: 0o600 });
  writeFileSync(
    configFile,
    `[domains.${name}]\nroot = ${JSON.stringify(root)}\nkey = { file = ${JSON.stringify(keyFile)} }\n`,
  );
  return {
    keyHex: key.toString("hex"),
    /** Seal `text` as the object `<kind>/<id>`, one record, as `put` appends it. */
    put(kind, id, text) {
      const reference = `${name}:${kind}/${id}`;
      const dir = join(root, "history", kind);
      mkdirSync(dir, { recursive: true, mode: 0o700 });
      chmodSync(dir, 0o700);
      const nonce = randomBytes(24);
      const encrypted = seal(
        key,
        nonce,
        Buffer.from(text, "utf8"),
        Buffer.from(reference, "utf8"),
      );
      writeFileSync(
        join(dir, id),
        `${JSON.stringify([[...nonce], [...encrypted]])}\n`,
        { mode: 0o600 },
      );
      return reference;
    },
  };
}
