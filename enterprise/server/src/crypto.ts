import crypto from 'node:crypto';

const ARGON2_MEMORY_KIB = 19456; // 19 MiB (OWASP minimum Argon2id recommendation)
const ARGON2_PASSES = 2;
const ARGON2_PARALLELISM = 1;
const ARGON2_TAG_LEN = 32;

const BASE32_ALPHABET = 'ABCDEFGHIJKLMNOPQRSTUVWXYZ234567';

export function sha256Hex(input: string): string {
  return crypto.createHash('sha256').update(input, 'utf8').digest('hex');
}

export function generateSecureToken(prefix: string, randomBytesLen = 32): string {
  return `${prefix}${crypto.randomBytes(randomBytesLen).toString('hex')}`;
}

export function generateEnrollmentKey(): string {
  const alphabet = 'ABCDEFGHJKLMNPQRSTUVWXYZ23456789'; // No 0/O/1/I ambiguity
  const bytes = crypto.randomBytes(12);
  let raw = '';
  for (let i = 0; i < 12; i++) {
    raw += alphabet[bytes[i] % alphabet.length];
  }
  return `WP-${raw.slice(0, 4)}-${raw.slice(4, 8)}-${raw.slice(8, 12)}`;
}

export function generateUnenrollOtp(): string {
  const alphabet = 'ABCDEFGHJKLMNPQRSTUVWXYZ23456789';
  const bytes = crypto.randomBytes(8);
  let raw = '';
  for (let i = 0; i < 8; i++) {
    raw += alphabet[bytes[i] % alphabet.length];
  }
  return `UNENROLL-${raw.slice(0, 4)}-${raw.slice(4, 8)}`;
}

export function hashPassword(password: string): string {
  const salt = crypto.randomBytes(16);
  const cryptoAny = crypto as unknown as {
    argon2Sync?: (
      algorithm: string,
      params: {
        message: string | Buffer;
        nonce: Buffer;
        parallelism: number;
        tagLength: number;
        memory: number;
        passes: number;
      },
    ) => Buffer;
  };

  if (typeof cryptoAny.argon2Sync === 'function') {
    const dk = cryptoAny.argon2Sync('argon2id', {
      message: password,
      nonce: salt,
      parallelism: ARGON2_PARALLELISM,
      tagLength: ARGON2_TAG_LEN,
      memory: ARGON2_MEMORY_KIB,
      passes: ARGON2_PASSES,
    });
    return `argon2id$m=${ARGON2_MEMORY_KIB},t=${ARGON2_PASSES},p=${ARGON2_PARALLELISM}$${salt.toString('base64url')}$${dk.toString('base64url')}`;
  }

  // Fallback for Node <24.7 runtimes without OpenSSL 3.5 Argon2id
  const dk = crypto.scryptSync(password, salt, 32, { N: 16384, r: 8, p: 1 });
  return `scrypt$N=16384,r=8,p=1$${salt.toString('base64url')}$${dk.toString('base64url')}`;
}

export function verifyPassword(password: string, encoded: string): boolean {
  const parts = encoded.split('$');
  if (parts.length !== 4) return false;
  const [algo, paramsStr, saltB64, hashB64] = parts;
  const salt = Buffer.from(saltB64, 'base64url');
  const expected = Buffer.from(hashB64, 'base64url');

  if (algo === 'argon2id') {
    const cryptoAny = crypto as unknown as {
      argon2Sync?: (
        algorithm: string,
        params: {
          message: string | Buffer;
          nonce: Buffer;
          parallelism: number;
          tagLength: number;
          memory: number;
          passes: number;
        },
      ) => Buffer;
    };
    if (typeof cryptoAny.argon2Sync !== 'function') return false;
    const params = Object.fromEntries(
      paramsStr.split(',').map((kv) => {
        const [k, v] = kv.split('=');
        return [k, Number(v)];
      }),
    );
    const actual = cryptoAny.argon2Sync('argon2id', {
      message: password,
      nonce: salt,
      memory: params.m || ARGON2_MEMORY_KIB,
      passes: params.t || ARGON2_PASSES,
      parallelism: params.p || ARGON2_PARALLELISM,
      tagLength: expected.length,
    });
    return actual.length === expected.length && crypto.timingSafeEqual(actual, expected);
  }

  if (algo === 'scrypt') {
    const actual = crypto.scryptSync(password, salt, expected.length, {
      N: 16384,
      r: 8,
      p: 1,
    });
    return actual.length === expected.length && crypto.timingSafeEqual(actual, expected);
  }

  return false;
}

export interface AdminJwtClaims {
  sub: string;
  orgId: string;
  email: string;
  role: 'owner' | 'admin' | 'viewer';
  jti: string;
  iat: number;
  exp: number;
}

function base64UrlJson(value: unknown): string {
  return Buffer.from(JSON.stringify(value), 'utf8').toString('base64url');
}

export function signAdminJwt(
  claims: Omit<AdminJwtClaims, 'iat' | 'exp'>,
  secret: string,
  ttlSec: number,
  nowMs = Date.now(),
): { token: string; exp: number } {
  const iat = Math.floor(nowMs / 1000);
  const exp = iat + ttlSec;
  const fullClaims: AdminJwtClaims = { ...claims, iat, exp };
  const headerB64 = base64UrlJson({ alg: 'HS256', typ: 'JWT' });
  const payloadB64 = base64UrlJson(fullClaims);
  const signingInput = `${headerB64}.${payloadB64}`;
  const sig = crypto
    .createHmac('sha256', secret)
    .update(signingInput, 'utf8')
    .digest('base64url');
  return { token: `${signingInput}.${sig}`, exp: exp * 1000 };
}

export function verifyAdminJwt(
  token: string,
  secret: string,
  nowMs = Date.now(),
): AdminJwtClaims | null {
  const parts = token.split('.');
  if (parts.length !== 3) return null;
  const [headerB64, payloadB64, sigB64] = parts;
  try {
    const header = JSON.parse(Buffer.from(headerB64, 'base64url').toString('utf8')) as {
      alg?: string;
      typ?: string;
    };
    if (header.alg !== 'HS256' || header.typ !== 'JWT') return null;

    const signingInput = `${headerB64}.${payloadB64}`;
    const expectedSig = crypto
      .createHmac('sha256', secret)
      .update(signingInput, 'utf8')
      .digest();
    const actualSig = Buffer.from(sigB64, 'base64url');
    if (expectedSig.length !== actualSig.length) return null;
    if (!crypto.timingSafeEqual(expectedSig, actualSig)) return null;

    const claims = JSON.parse(
      Buffer.from(payloadB64, 'base64url').toString('utf8'),
    ) as AdminJwtClaims;

    const nowSec = Math.floor(nowMs / 1000);
    if (!claims.sub || !claims.orgId || !claims.jti || !claims.role) return null;
    if (typeof claims.exp !== 'number' || claims.exp <= nowSec) return null;
    return claims;
  } catch {
    return null;
  }
}

export function base32Encode(buf: Buffer): string {
  let bits = 0;
  let value = 0;
  let out = '';
  for (const byte of buf) {
    value = (value << 8) | byte;
    bits += 8;
    while (bits >= 5) {
      out += BASE32_ALPHABET[(value >>> (bits - 5)) & 31];
      bits -= 5;
    }
  }
  if (bits > 0) {
    out += BASE32_ALPHABET[(value << (5 - bits)) & 31];
  }
  return out;
}

export function base32Decode(str: string): Buffer {
  const clean = str.toUpperCase().replace(/[^A-Z2-7]/g, '');
  let bits = 0;
  let value = 0;
  const bytes: number[] = [];
  for (const ch of clean) {
    const idx = BASE32_ALPHABET.indexOf(ch);
    if (idx === -1) continue;
    value = (value << 5) | idx;
    bits += 5;
    if (bits >= 8) {
      bytes.push((value >>> (bits - 8)) & 0xff);
      bits -= 8;
    }
  }
  return Buffer.from(bytes);
}

export function generateTotpSecret(): string {
  return base32Encode(crypto.randomBytes(20));
}

export function buildTotpUri(secret: string, email: string, issuer = 'WattPulse Enterprise'): string {
  const encIssuer = encodeURIComponent(issuer);
  const encEmail = encodeURIComponent(email);
  return `otpauth://totp/${encIssuer}:${encEmail}?secret=${secret}&issuer=${encIssuer}&algorithm=SHA1&digits=6&period=30`;
}

export function computeTotpCode(secretBase32: string, counter: number): string {
  const key = base32Decode(secretBase32);
  const msg = Buffer.alloc(8);
  const hi = Math.floor(counter / 0x100000000);
  const lo = counter >>> 0;
  msg.writeUInt32BE(hi, 0);
  msg.writeUInt32BE(lo, 4);
  const hmac = crypto.createHmac('sha1', key).update(msg).digest();
  const offset = hmac[hmac.length - 1] & 0x0f;
  const binCode =
    ((hmac[offset] & 0x7f) << 24) |
    ((hmac[offset + 1] & 0xff) << 16) |
    ((hmac[offset + 2] & 0xff) << 8) |
    (hmac[offset + 3] & 0xff);
  return String(binCode % 1_000_000).padStart(6, '0');
}

export function verifyTotpCode(
  secretBase32: string,
  code: string,
  nowMs = Date.now(),
  windowSteps = 1,
): boolean {
  const clean = code.replace(/\s+/g, '');
  if (!/^\d{6}$/.test(clean)) return false;
  const currentStep = Math.floor(nowMs / 1000 / 30);
  const target = Buffer.from(clean, 'utf8');
  for (let delta = -windowSteps; delta <= windowSteps; delta++) {
    const candidate = Buffer.from(computeTotpCode(secretBase32, currentStep + delta), 'utf8');
    if (crypto.timingSafeEqual(candidate, target)) return true;
  }
  return false;
}
