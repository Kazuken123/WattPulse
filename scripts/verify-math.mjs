#!/usr/bin/env node
/**
 * WattPulse Mandatory Math Proof Guardrail
 *
 * Runs all 3 verification layers:
 *   1. Z3 SMT formal mathematical proofs (universal ∀ proofs over ℝ and ℤ)
 *   2. TypeScript + Enterprise Server property-based & golden parity tests
 *   3. Rust Tauri backend property-based, thermal/SRUM & golden parity tests
 *
 * Exits with non-zero status on the first failure.
 */

import { spawnSync } from 'node:child_process';
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const rootDir = resolve(dirname(fileURLToPath(import.meta.url)), '..');
const isWin = process.platform === 'win32';
const cargoBin = isWin ? 'cargo.exe' : 'cargo';

function makeNpxStep(name, vitestArgs) {
  return isWin
    ? { name, cmd: 'cmd.exe', args: ['/d', '/s', '/c', 'npx.cmd', ...vitestArgs] }
    : { name, cmd: 'npx', args: vitestArgs };
}

const steps = [
  makeNpxStep('1/3 Z3 SMT Formal Mathematical Proofs', [
    'vitest',
    'run',
    'tests/mathProofs.z3.test.ts',
  ]),
  makeNpxStep('2/3 TypeScript & Enterprise Property + Parity Tests', [
    'vitest',
    'run',
    'tests/mathProperties.test.ts',
    'tests/tariff.test.ts',
    'tests/savingsModel.test.ts',
    'tests/powerModes.test.ts',
    'tests/dailyHistory.test.ts',
  ]),
  {
    name: '3/3 Rust Math Guardrail & TS<->Rust Parity Tests',
    cmd: cargoBin,
    args: ['test', '--manifest-path', 'src-tauri/Cargo.toml', '--lib', 'math_guardrail_tests'],
  },
];

console.log('=== WattPulse Math Proof Guardrail ===');

for (const step of steps) {
  console.log(`\n>>> [${step.name}]`);
  const res = spawnSync(step.cmd, step.args, {
    cwd: rootDir,
    stdio: 'inherit',
  });
  if (res.error) {
    console.error(`FAILED to execute ${step.cmd}:`, res.error.message);
    process.exit(1);
  }
  if (res.status !== 0) {
    console.error(`\n[GUARDRAIL BLOCKED] ${step.name} failed with exit code ${res.status}.`);
    console.error('All math proofs and parity checks must pass before any task is done.');
    process.exit(res.status ?? 1);
  }
}

console.log('\n=== ALL MATH PROOFS & PARITY CHECKS PASSED ===');
