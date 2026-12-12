/**
 * Zero-dependency Ulrich Drepper glibc `$6$` SHA-512 crypt (5,000 rounds) powered by WebCrypto
 * (`globalThis.crypto.subtle.digest("SHA-512", ...)`).
 *
 * Produces byte-identical Linux PAM / `/etc/shadow` / Subiquity / Anaconda Kickstart password hashes
 * locally inside the browser or Node 22 without sending plaintext passwords over any network.
 */

const CRYPT_B64 =
  "./0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";

async function sha512(parts: Uint8Array[]): Promise<Uint8Array> {
  let total = 0;
  for (const p of parts) total += p.length;
  const merged = new Uint8Array(total);
  let off = 0;
  for (const p of parts) {
    merged.set(p, off);
    off += p.length;
  }
  const digest = await globalThis.crypto.subtle.digest("SHA-512", merged);
  return new Uint8Array(digest);
}

function encode24BitCrypt(b2: number, b1: number, b0: number, n: number): string {
  let w = ((b2 & 0xff) << 16) | ((b1 & 0xff) << 8) | (b0 & 0xff);
  let out = "";
  for (let i = 0; i < n; i++) {
    out += CRYPT_B64[w & 0x3f];
    w >>>= 6;
  }
  return out;
}

export function generateCryptSalt(len = 16): string {
  const n = Math.max(8, Math.min(16, len));
  const rnd = new Uint8Array(n);
  globalThis.crypto.getRandomValues(rnd);
  let salt = "";
  for (let i = 0; i < n; i++) {
    salt += CRYPT_B64[rnd[i] & 0x3f];
  }
  return salt;
}

/**
 * Compute `$6$<salt>$<hash>` (5,000 rounds) per Ulrich Drepper's SHA-crypt specification.
 */
export async function sha512Crypt(
  password: string,
  explicitSalt?: string,
): Promise<string> {
  if ([...password].length < 4) {
    throw new Error("field `password`: must be at least 4 characters");
  }
  const enc = new TextEncoder();
  const key = enc.encode(password);
  if (key.length > 1024) {
    throw new Error("field `password`: is unreasonably long");
  }

  const rawSalt = explicitSalt ?? generateCryptSalt(16);
  const cleanSalt = rawSalt.slice(0, 16);
  if (!/^[./0-9A-Za-z]{1,16}$/.test(cleanSalt)) {
    throw new Error("Invalid SHA-512 crypt salt alphabet");
  }
  const salt = enc.encode(cleanSalt);

  // Steps 4..8: Digest B = SHA-512(key + salt + key)
  const digestB = await sha512([key, salt, key]);

  // Steps 1..3, 9..12: Build Digest A input
  const aParts: Uint8Array[] = [key, salt];
  for (let cnt = key.length; cnt > 0; cnt -= 64) {
    aParts.push(cnt > 64 ? digestB : digestB.subarray(0, cnt));
  }
  for (let cnt = key.length; cnt > 0; cnt >>>= 1) {
    aParts.push((cnt & 1) !== 0 ? digestB : key);
  }
  const digestA = await sha512(aParts);

  // Steps 13..16: Byte sequence P of length key.length from DP = SHA-512(key * key.length)
  const dpParts: Uint8Array[] = [];
  for (let i = 0; i < key.length; i++) dpParts.push(key);
  const digestDP = await sha512(dpParts);
  const seqP = new Uint8Array(key.length);
  for (let off = 0; off < key.length; off += 64) {
    const chunk = Math.min(64, key.length - off);
    seqP.set(digestDP.subarray(0, chunk), off);
  }

  // Steps 17..20: Byte sequence S of length salt.length from DS = SHA-512(salt * (16 + A[0]))
  const dsParts: Uint8Array[] = [];
  const dsCount = 16 + digestA[0];
  for (let i = 0; i < dsCount; i++) dsParts.push(salt);
  const digestDS = await sha512(dsParts);
  const seqS = new Uint8Array(salt.length);
  for (let off = 0; off < salt.length; off += 64) {
    const chunk = Math.min(64, salt.length - off);
    seqS.set(digestDS.subarray(0, chunk), off);
  }

  // Step 21: 5,000 rounds
  let cur: Uint8Array = digestA;
  const roundBuf = new Uint8Array(key.length * 2 + salt.length + 64);
  for (let r = 0; r < 5000; r++) {
    let pos = 0;
    const odd = (r & 1) !== 0;
    const first = odd ? seqP : cur;
    roundBuf.set(first, pos);
    pos += first.length;

    if (r % 3 !== 0 && seqS.length > 0) {
      roundBuf.set(seqS, pos);
      pos += seqS.length;
    }
    if (r % 7 !== 0 && seqP.length > 0) {
      roundBuf.set(seqP, pos);
      pos += seqP.length;
    }

    const last = odd ? cur : seqP;
    roundBuf.set(last, pos);
    pos += last.length;

    const d = await globalThis.crypto.subtle.digest(
      "SHA-512",
      roundBuf.subarray(0, pos),
    );
    cur = new Uint8Array(d);
  }

  const c = cur;
  const body =
    encode24BitCrypt(c[0], c[21], c[42], 4) +
    encode24BitCrypt(c[22], c[43], c[1], 4) +
    encode24BitCrypt(c[44], c[2], c[23], 4) +
    encode24BitCrypt(c[3], c[24], c[45], 4) +
    encode24BitCrypt(c[25], c[46], c[4], 4) +
    encode24BitCrypt(c[47], c[5], c[26], 4) +
    encode24BitCrypt(c[6], c[27], c[48], 4) +
    encode24BitCrypt(c[28], c[49], c[7], 4) +
    encode24BitCrypt(c[50], c[8], c[29], 4) +
    encode24BitCrypt(c[9], c[30], c[51], 4) +
    encode24BitCrypt(c[31], c[52], c[10], 4) +
    encode24BitCrypt(c[53], c[11], c[32], 4) +
    encode24BitCrypt(c[12], c[33], c[54], 4) +
    encode24BitCrypt(c[34], c[55], c[13], 4) +
    encode24BitCrypt(c[56], c[14], c[35], 4) +
    encode24BitCrypt(c[15], c[36], c[57], 4) +
    encode24BitCrypt(c[37], c[58], c[16], 4) +
    encode24BitCrypt(c[59], c[17], c[38], 4) +
    encode24BitCrypt(c[18], c[39], c[60], 4) +
    encode24BitCrypt(c[40], c[61], c[19], 4) +
    encode24BitCrypt(c[62], c[20], c[41], 4) +
    encode24BitCrypt(0, 0, c[63], 2);

  return `$6$${cleanSalt}$${body}`;
}
