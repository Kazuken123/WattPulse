# Mandatory Math Proof Guardrail (WattPulse)

**No task in this repository is considered done until all mathematical proofs and cross-engine parity tests pass.**

## Required Gate Before Finishing Any Task
1. Run `npm run verify:math` (on Windows PowerShell: `npm.cmd run verify:math`) before marking any task complete.
2. All 3 verification layers must pass with exit code `0`:
   - **Layer 1 — Z3 SMT Formal Proofs** (`tests/mathProofs.z3.test.ts`): Universal mathematical theorems proved over real/integer arithmetic (`unsat` negation).
   - **Layer 2 — TypeScript & Enterprise Property + Parity Tests** (`tests/mathProperties.test.ts` + core unit suites): `fast-check` randomized invariant checks and golden vector parity.
   - **Layer 3 — Rust Math Guardrail & Parity Tests** (`src-tauri/src/math_guardrail_tests.rs`): Rust property checks, SRUM conversions, Windows-only thermal MSR/SMN decoding, and shared golden vector parity against `tests/fixtures/math-parity-vectors.json`.

The runner in `scripts/verify-math.mjs` stops at the first failure. Report the failing layer and rerun the entire gate after fixing it. Layer 2 exercises Enterprise tariff logic through the root tests. Layer 3 selects the Rust library's math tests. Run the full suites in [CONTRIBUTING.md](../../CONTRIBUTING.md) before a pull request.

## Rules When Adding or Modifying Math
- **Single Source of Truth Across Engines:** Any formula shared between TypeScript (`src/lib/`), Enterprise Server (`enterprise/server/src/`), and Rust (`src-tauri/src/`) MUST be updated in all engines together and locked with a shared golden vector in `tests/fixtures/math-parity-vectors.json`.
- **Prove New Formulas:** Any new calculation (tariff, billing cycle, energy conversion, PSU efficiency, forecast, budget cap, savings counterfactual, thermal decoding) MUST add:
  1. A Z3 SMT universal invariant proof in `tests/mathProofs.z3.test.ts`,
  2. A property-based check in `tests/mathProperties.test.ts` (and `src-tauri/src/math_guardrail_tests.rs` if implemented in Rust),
  3. Golden parity vectors if shared across languages.
- **Never Relax Proofs to Make Tests Pass:** If a Z3 proof or parity test fails, fix the implementation bug rather than weakening tolerances or removing assertions.
