import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import { createEnterpriseApp } from './app.js';

const PORT = Number(process.env.PORT ?? 4780);
const HOST = process.env.HOST ?? '0.0.0.0';
const DATA_DIR = path.resolve(process.env.WATTPULSE_DATA_DIR ?? './data');
const DB_PATH = path.join(DATA_DIR, 'enterprise.sqlite');

function resolveJwtSecret(): string {
  if (process.env.WATTPULSE_JWT_SECRET && process.env.WATTPULSE_JWT_SECRET.length >= 32) {
    return process.env.WATTPULSE_JWT_SECRET;
  }
  fs.mkdirSync(DATA_DIR, { recursive: true });
  const secretFile = path.join(DATA_DIR, '.jwt-secret');
  if (fs.existsSync(secretFile)) {
    const existing = fs.readFileSync(secretFile, 'utf8').trim();
    if (existing.length >= 32) return existing;
  }
  const generated = crypto.randomBytes(48).toString('hex');
  fs.writeFileSync(secretFile, generated, { mode: 0o600 });
  return generated;
}

async function main() {
  const jwtSecret = resolveJwtSecret();
  const { app } = await createEnterpriseApp({
    dbPath: DB_PATH,
    jwtSecret,
    logger: process.env.NODE_ENV !== 'test',
  });

  await app.listen({ port: PORT, host: HOST });
  console.log(`[WattPulse Enterprise] Server listening on http://${HOST}:${PORT}`);
  console.log(`[WattPulse Enterprise] Database: ${DB_PATH}`);
}

main().catch((err) => {
  console.error('[WattPulse Enterprise] Fatal startup error:', err);
  process.exit(1);
});
