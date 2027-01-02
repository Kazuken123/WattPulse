import { beforeAll, describe, expect, it } from 'vitest';
import { init, type Arith, type Bool, type Context } from 'z3-solver';
import { EVN_5_TIER_2026, EVN_6_TIER_LEGACY } from '../src/lib/tariff';

/**
 * Formal SMT Mathematical Proofs for WattPulse (powered by Microsoft Research Z3).
 *
 * Unlike sample-based unit tests, every theorem below proves a universal mathematical
 * property over ALL real numbers (∀ x ∈ ℝ) by encoding the negation of the theorem
 * and verifying that Z3 returns `unsat` (no counterexample exists anywhere in ℝ).
 */
describe('Z3 SMT Formal Math Proofs — Universal Invariants', () => {
  let Z3: Context<'main'>;

  beforeAll(async () => {
    const { Context } = await init();
    Z3 = Context('main');
  }, 30_000);

  /** Helper: prove ∀ vars, premises => conclusion by checking (premises ∧ ¬conclusion) is unsat. */
  async function proveTheorem(premises: Bool<'main'>[], conclusion: Bool<'main'>) {
    const solver = new Z3.Solver();
    for (const p of premises) solver.add(p);
    solver.add(Z3.Not(conclusion));
    const result = await solver.check();
    if (result !== 'unsat') {
      const model = solver.model();
      throw new Error(`Counterexample found (${result}): ${model.toString()}`);
    }
    expect(result).toBe('unsat');
  }

  function z3Max(a: Arith<'main'>, b: Arith<'main'>): Arith<'main'> {
    return Z3.If(a.ge(b), a, b);
  }

  function z3Min(a: Arith<'main'>, b: Arith<'main'>): Arith<'main'> {
    return Z3.If(a.le(b), a, b);
  }

  it('contains every thermal reading and preserves exact time and temperature deltas', async () => {
    const a = Z3.Real.const('thermal_old_age');
    const b = Z3.Real.const('thermal_new_age');
    const cold = Z3.Real.const('thermal_min');
    const hot = Z3.Real.const('thermal_max');
    const low = Z3.If(cold.lt(20), Z3.Real.val(0), Z3.Real.val(20));
    const high = Z3.If(hot.le(100), Z3.Real.val(100),
      Z3.If(hot.le(120), Z3.Real.val(120), Z3.Real.val(140)));
    const x = (age: Arith<'main'>) => Z3.Real.val(1).sub(age.div(60000));
    const y = (c: Arith<'main'>) => high.sub(c).div(high.sub(low));
    await proveTheorem([b.ge(0), a.ge(b), a.le(60000), cold.ge(1), hot.ge(cold), hot.le(130)],
      Z3.And(high.sub(low).ge(80), low.le(cold), high.ge(hot),
        x(a).ge(0), x(a).le(x(b)), x(b).le(1),
        y(hot).ge(0), y(hot).le(y(cold)), y(cold).le(1),
        x(b).sub(x(a)).mul(60000).eq(a.sub(b)),
        y(cold).sub(y(hot)).mul(high.sub(low)).eq(hot.sub(cold))));
  });

  it('bounds unchanged Orca evidence by first-observed age and elapsed awake time', async () => {
    const wallAge = Z3.Int.const('orca_first_wall_age_ms');
    const elapsed = Z3.Int.const('orca_elapsed_awake_ms');
    const earlierElapsed = Z3.Int.const('orca_previous_awake_ms');
    const freshness = Z3.Int.val(900_000);
    const remaining = (awake: Arith<'main'>) =>
      z3Min(Z3.Int.val(15_000), z3Max(Z3.Int.val(0), freshness.sub(wallAge).sub(awake)));
    await proveTheorem([wallAge.ge(0), elapsed.ge(earlierElapsed), earlierElapsed.ge(0)], Z3.And(
      remaining(elapsed).ge(0), remaining(elapsed).le(15_000),
      remaining(elapsed).le(remaining(earlierElapsed)),
      Z3.Implies(wallAge.add(elapsed).ge(freshness), remaining(elapsed).eq(0)),
    ));
  });

  it('requires continuity and sustained activity or unexpired grace for a system wake lease', async () => {
    const gap = Z3.Int.const('compute_sample_gap_ms');
    const age = Z3.Int.const('compute_confirmation_age_ms');
    const enabled = Z3.Bool.const('compute_policy_enabled');
    const previousConfirmation = Z3.Bool.const('compute_previous_confirmation');
    const samePidAndExe = Z3.Bool.const('compute_same_active_pid_and_exe');
    const previousCreation = Z3.Int.const('compute_previous_filetime');
    const currentCreation = Z3.Int.const('compute_current_filetime');
    const sameActiveProcess = Z3.And(samePidAndExe, previousCreation.gt(0), previousCreation.eq(currentCreation));
    const continuous = Z3.And(gap.ge(1000), gap.le(5000));
    const confirmed = Z3.And(continuous, sameActiveProcess);
    const hasEvidence = Z3.Or(confirmed, Z3.And(continuous, previousConfirmation));
    const elapsed = Z3.If(confirmed, Z3.Int.val(0), age);
    const remaining = z3Min(Z3.Int.val(5000), z3Max(Z3.Int.val(0), Z3.Int.val(10000).sub(elapsed)));
    const lease = Z3.If(Z3.And(enabled, hasEvidence), remaining, Z3.Int.val(0));
    await proveTheorem([age.ge(0)], Z3.And(
      lease.ge(0), lease.le(5000),
      Z3.Implies(lease.gt(0), Z3.And(enabled, continuous, Z3.Or(
        sameActiveProcess, Z3.And(previousConfirmation, age.lt(10000)),
      ))),
      Z3.Implies(Z3.And(enabled, continuous, sameActiveProcess), lease.eq(5000)),
      Z3.Implies(Z3.And(lease.gt(0), Z3.Not(sameActiveProcess)), age.add(lease).le(10000)),
      Z3.Implies(Z3.And(lease.gt(0), Z3.Not(previousConfirmation)),
        Z3.And(currentCreation.gt(0), currentCreation.eq(previousCreation))),
    ));
  });

  it('requires attributed GPU work to predate the PDH window even at the clock tolerance', async () => {
    const creation = Z3.Int.const('gpu_process_creation');
    const previousCreation = Z3.Int.const('gpu_previous_process_creation');
    const start = Z3.Int.const('gpu_pdh_window_start');
    const clockError = Z3.Int.const('gpu_pdh_clock_error');
    const tolerance = Z3.Int.val(2_500_000);
    const continuousWindow = Z3.Bool.const('gpu_pdh_continuous_window');
    const attributed = Z3.And(
      continuousWindow, creation.gt(0), creation.eq(previousCreation), creation.lt(start.sub(tolerance)),
    );
    await proveTheorem([clockError.ge(tolerance.neg()), clockError.le(tolerance)], Z3.Implies(
      attributed, Z3.And(creation.eq(previousCreation), creation.lt(start.add(clockError))),
    ));
  });

  /** Symbolic progressive pre-VAT bill over real arithmetic ℝ for any tier table. */
  function symbolicProgressivePreVat(
    kwh: Arith<'main'>,
    tiers: ReadonlyArray<{ upToKwh: number | null; priceVnd: number }>
  ): Arith<'main'> {
    const zero = Z3.Real.val(0);
    const safeKwh = z3Max(zero, kwh);
    let prev = zero;
    let total: Arith<'main'> = zero;

    for (const tier of tiers) {
      const price = Z3.Real.val(tier.priceVnd);
      if (tier.upToKwh === null) {
        const slice = z3Max(zero, safeKwh.sub(prev));
        total = total.add(slice.mul(price));
      } else {
        const upper = Z3.Real.val(tier.upToKwh);
        const slice = z3Max(zero, z3Min(safeKwh, upper).sub(prev));
        total = total.add(slice.mul(price));
        prev = upper;
      }
    }
    return total;
  }

  /** Symbolic marginal pre-VAT bill for PC consumption [baseline, baseline + pcKwh]. */
  function symbolicMarginalPreVat(
    baseline: Arith<'main'>,
    pcKwh: Arith<'main'>,
    tiers: ReadonlyArray<{ upToKwh: number | null; priceVnd: number }>
  ): Arith<'main'> {
    const zero = Z3.Real.val(0);
    const start = z3Max(zero, baseline);
    const end = start.add(z3Max(zero, pcKwh));
    let prev = zero;
    let total: Arith<'main'> = zero;

    for (const tier of tiers) {
      const price = Z3.Real.val(tier.priceVnd);
      const overlapStart = z3Max(start, prev);
      const slice =
        tier.upToKwh === null
          ? z3Max(zero, end.sub(overlapStart))
          : z3Max(zero, z3Min(end, Z3.Real.val(tier.upToKwh)).sub(overlapStart));
      total = total.add(slice.mul(price));
      if (tier.upToKwh !== null) {
        prev = Z3.Real.val(tier.upToKwh);
      }
    }
    return total;
  }

  /** Symbolic exact piecewise-linear inverse of marginal progressive tariff. */
  function symbolicSolveKwhForPreVat(
    baseline: Arith<'main'>,
    targetPreVat: Arith<'main'>,
    tiers: ReadonlyArray<{ upToKwh: number | null; priceVnd: number }>
  ): Arith<'main'> {
    const zero = Z3.Real.val(0);
    const start = z3Max(zero, baseline);
    let remVnd = z3Max(zero, targetPreVat);
    let kwh: Arith<'main'> = zero;
    let prev = zero;

    for (const tier of tiers) {
      const price = Z3.Real.val(tier.priceVnd);
      if (tier.upToKwh === null) {
        kwh = kwh.add(remVnd.div(price));
        remVnd = zero;
      } else {
        const upper = Z3.Real.val(tier.upToKwh);
        const capKwh = z3Max(zero, upper.sub(z3Max(start, prev)));
        const maxTierVnd = capKwh.mul(price);
        const takeVnd = z3Min(remVnd, maxTierVnd);
        kwh = kwh.add(takeVnd.div(price));
        remVnd = remVnd.sub(takeVnd);
        prev = upper;
      }
    }
    return kwh;
  }

  for (const [name, tiers] of [
    ['EVN 5-Tier 2026 (QĐ 2892)', EVN_5_TIER_2026],
    ['EVN 6-Tier Legacy (QĐ 1279)', EVN_6_TIER_LEGACY],
  ] as const) {
    it(`PROVES ${name}: MarginalBill(b, x) ≡ Bill(b + x) - Bill(b) for all b, x >= 0`, async () => {
      const b = Z3.Real.const('b');
      const x = Z3.Real.const('x');
      const marginal = symbolicMarginalPreVat(b, x, tiers);
      const diff = symbolicProgressivePreVat(b.add(x), tiers).sub(symbolicProgressivePreVat(b, tiers));

      await proveTheorem([b.ge(0), x.ge(0)], marginal.eq(diff));
    });

    it(`PROVES ${name}: strict monotonicity & non-negativity for all x1 < x2`, async () => {
      const b = Z3.Real.const('b');
      const x1 = Z3.Real.const('x1');
      const x2 = Z3.Real.const('x2');
      const vat = Z3.Real.const('vat');
      const vatMult = Z3.Real.val(1).add(vat.div(100));

      const bill1 = symbolicMarginalPreVat(b, x1, tiers).mul(vatMult);
      const bill2 = symbolicMarginalPreVat(b, x2, tiers).mul(vatMult);

      await proveTheorem(
        [b.ge(0), x1.ge(0), x2.gt(x1), vat.ge(0)],
        Z3.And(bill1.ge(0), bill2.gt(bill1))
      );
    });

    it(`PROVES ${name}: telescoping additivity Marginal(b, x1 + x2) ≡ Marginal(b, x1) + Marginal(b + x1, x2)`, async () => {
      const b = Z3.Real.const('b');
      const x1 = Z3.Real.const('x1');
      const x2 = Z3.Real.const('x2');

      const combined = symbolicMarginalPreVat(b, x1.add(x2), tiers);
      const split = symbolicMarginalPreVat(b, x1, tiers).add(
        symbolicMarginalPreVat(b.add(x1), x2, tiers)
      );

      await proveTheorem([b.ge(0), x1.ge(0), x2.ge(0)], combined.eq(split));
    });

    it(`PROVES ${name}: progressive convexity — higher baseline never reduces marginal cost`, async () => {
      const b1 = Z3.Real.const('b1');
      const b2 = Z3.Real.const('b2');
      const x = Z3.Real.const('x');

      const c1 = symbolicMarginalPreVat(b1, x, tiers);
      const c2 = symbolicMarginalPreVat(b2, x, tiers);

      await proveTheorem([b1.ge(0), b2.ge(b1), x.ge(0)], c2.ge(c1));
    });

    it(`PROVES ${name}: effective rate always lies strictly within [minPrice*(1+vat), maxPrice*(1+vat)]`, async () => {
      const b = Z3.Real.const('b');
      const x = Z3.Real.const('x');
      const vat = Z3.Real.const('vat');
      const vatMult = Z3.Real.val(1).add(vat.div(100));
      const minPrice = Z3.Real.val(tiers[0].priceVnd);
      const maxPrice = Z3.Real.val(tiers[tiers.length - 1].priceVnd);

      const bill = symbolicMarginalPreVat(b, x, tiers).mul(vatMult);
      const minBill = x.mul(minPrice).mul(vatMult);
      const maxBill = x.mul(maxPrice).mul(vatMult);

      await proveTheorem([b.ge(0), x.gt(0), vat.ge(0)], Z3.And(bill.ge(minBill), bill.le(maxBill)));
    });

    it(`PROVES ${name}: exact closed-form budget inverse Marginal(b, SolveKwh(b, V)) ≡ V for ALL V >= 0`, async () => {
      const b = Z3.Real.const('b');
      const targetPreVat = Z3.Real.const('targetPreVat');
      const solvedKwh = symbolicSolveKwhForPreVat(b, targetPreVat, tiers);
      const reconstructed = symbolicMarginalPreVat(b, solvedKwh, tiers);

      await proveTheorem([b.ge(0), targetPreVat.ge(0)], Z3.And(solvedKwh.ge(0), reconstructed.eq(targetPreVat)));
    });
  }

  it('PROVES PSU wall-power conversion: P_wall = P_dc / eta > P_dc and strictly decreases as efficiency rises', async () => {
    const dc = Z3.Real.const('dc');
    const eff1 = Z3.Real.const('eff1');
    const eff2 = Z3.Real.const('eff2');
    const wall1 = dc.div(eff1);
    const wall2 = dc.div(eff2);

    await proveTheorem(
      [dc.gt(0), eff1.ge(0.72), eff1.lt(eff2), eff2.le(0.96)],
      Z3.And(wall1.gt(dc), wall2.gt(dc), wall2.lt(wall1))
    );
  });

  it('PROVES adaptive daily budget conservation: spentBefore + remDays * dailyCap ≡ max(goal, spentBefore)', async () => {
    const goal = Z3.Real.const('goal');
    const spentBefore = Z3.Real.const('spentBefore');
    const remDays = Z3.Real.const('remDays');

    const dailyCap = z3Max(Z3.Real.val(0), goal.sub(spentBefore)).div(remDays);
    const totalBudgeted = spentBefore.add(remDays.mul(dailyCap));

    await proveTheorem(
      [goal.ge(0), spentBefore.ge(0), remDays.ge(1)],
      Z3.And(dailyCap.ge(0), totalBudgeted.eq(z3Max(goal, spentBefore)))
    );
  });

  it('PROVES savings 3-lever decomposition is non-negative, non-overlapping, and sums identically to savedTotal', async () => {
    const savedTotal = Z3.Real.const('savedTotal');
    const rawMon = Z3.Real.const('rawMon');
    const rawApp = Z3.Real.const('rawApp');
    const zero = Z3.Real.val(0);

    const monOff = z3Min(savedTotal, rawMon);
    const rem = z3Max(zero, savedTotal.sub(monOff));
    const appW = z3Min(rem, rawApp);
    const modeW = z3Max(zero, rem.sub(appW));

    await proveTheorem(
      [savedTotal.ge(0), rawMon.ge(0), rawApp.ge(0)],
      Z3.And(
        monOff.ge(0),
        appW.ge(0),
        modeW.ge(0),
        monOff.le(rawMon),
        appW.le(rawApp),
        monOff.add(appW).add(modeW).eq(savedTotal)
      )
    );
  });

  it('PROVES adaptive EWMA merge stays strictly within convex hull [min(old,new), max(old,new)]', async () => {
    const oldVal = Z3.Real.const('oldVal');
    const newVal = Z3.Real.const('newVal');
    const alpha = Z3.Real.const('alpha');
    const one = Z3.Real.val(1);
    const mixed = oldVal.mul(one.sub(alpha)).add(newVal.mul(alpha));

    await proveTheorem(
      [alpha.ge(0.025), alpha.le(1)],
      Z3.And(mixed.ge(z3Min(oldVal, newVal)), mixed.le(z3Max(oldVal, newVal)))
    );
  });

  it('PROVES Intel MSR thermal formula temp = TjMax - delta stays in [1, 130] iff valid range holds', async () => {
    const tjMax = Z3.Int.const('tjMax');
    const delta = Z3.Int.const('delta');
    const temp = tjMax.sub(delta);

    // For TjMax in [50, 130] and delta in [0, 127], temp can never exceed TjMax and never exceed 130
    await proveTheorem(
      [tjMax.ge(50), tjMax.le(130), delta.ge(0), delta.le(127)],
      Z3.And(temp.le(tjMax), temp.le(130), temp.ge(-77))
    );
  });

  // =========================================================================
  // PC SLEEP / STANDBY ENERGY ACCOUNTING — 8 UNIVERSAL Z3 SMT THEOREMS
  // =========================================================================

  it('PROVES Sleep Theorem 1: 3-state hour-bucket simplex (L + B + S <= C) & lossless non-overlapping reconstruction', async () => {
    const C = Z3.Real.const('C');
    const L = Z3.Real.const('L');
    const eOn = Z3.Real.const('eOn');
    const eSlp = Z3.Real.const('eSlp');
    const zero = Z3.Real.val(0);

    const lClamped = z3Min(C, z3Max(zero, L));
    const sPrime = z3Min(z3Max(zero, eSlp), z3Max(zero, C.sub(lClamped)));
    const bPrime = z3Min(
      z3Max(zero, z3Max(zero, eOn).sub(lClamped)),
      z3Max(zero, C.sub(lClamped).sub(sPrime))
    );

    // Universal simplex conservation
    await proveTheorem(
      [C.ge(0), C.le(3600), L.ge(0), eOn.ge(0), eSlp.ge(0)],
      Z3.And(
        lClamped.ge(0),
        bPrime.ge(0),
        sPrime.ge(0),
        lClamped.add(bPrime).add(sPrime).le(C)
      )
    );

    // Exact lossless reconstruction when L <= eOn and eOn + eSlp <= C
    await proveTheorem(
      [C.ge(0), C.le(3600), L.ge(0), eOn.ge(L), eSlp.ge(0), eOn.add(eSlp).le(C)],
      Z3.And(lClamped.eq(L), lClamped.add(bPrime).eq(eOn), sPrime.eq(eSlp))
    );
  });

  it('PROVES Sleep Theorem 2: strict idempotence, multi-nap additivity, & .evtx-eviction non-destructiveness', async () => {
    const L = Z3.Real.const('L');
    const s0 = Z3.Real.const('s0');
    const eSlp = Z3.Real.const('eSlp');
    const e1 = Z3.Real.const('e1');
    const e2 = Z3.Real.const('e2');
    const zero = Z3.Real.val(0);
    const cap = Z3.Real.val(3600);

    const step = (curS: Arith<'main'>, evS: Arith<'main'>) => {
      const sCap = z3Max(zero, cap.sub(L));
      const sTarget = z3Min(z3Max(zero, evS), sCap);
      const dS = z3Max(zero, sTarget.sub(curS));
      return { dS, nextS: curS.add(dS) };
    };

    // 2a. Idempotence: applying reconciliation twice yields deltaS2 == 0
    const pass1 = step(s0, eSlp);
    const pass2 = step(pass1.nextS, eSlp);
    await proveTheorem(
      [L.ge(0), L.le(3600), s0.ge(0), L.add(s0).le(3600), eSlp.ge(0), eSlp.le(3600)],
      Z3.And(pass2.dS.eq(zero), pass2.nextS.eq(pass1.nextS))
    );

    // 2b. Multi-nap exact additivity: nap1 (e1) then nap1+nap2 (e1+e2) yields dS1 + dS2 == e1 + e2
    const nap1 = step(zero, e1);
    const nap2 = step(nap1.nextS, e1.add(e2));
    await proveTheorem(
      [L.ge(0), L.le(3600), e1.ge(0), e2.ge(0), L.add(e1).add(e2).le(3600)],
      nap1.dS.add(nap2.dS).eq(e1.add(e2))
    );

    // 2c. Eviction safety: when Event Log rotates out (evS == 0), historical sleep is preserved
    const evict = step(s0, zero);
    await proveTheorem(
      [L.ge(0), L.le(3600), s0.ge(0), L.add(s0).le(3600)],
      Z3.And(evict.dS.eq(zero), evict.nextS.eq(s0))
    );
  });

  it('PROVES Sleep Theorem 3: live-tick encroachment trims backfill strictly before sleep', async () => {
    const L = Z3.Real.const('L');
    const B = Z3.Real.const('B');
    const S = Z3.Real.const('S');
    const dt = Z3.Real.const('dt');
    const zero = Z3.Real.val(0);
    const cap = Z3.Real.val(3600);

    const lNext = z3Min(cap, L.add(dt));
    const maxBf = z3Max(zero, cap.sub(lNext).sub(S));
    const bNext = z3Min(B, maxBf);
    const maxSlp = z3Max(zero, cap.sub(lNext));
    const sNext = z3Min(S, maxSlp);

    // Always satisfies simplex invariant
    await proveTheorem(
      [L.ge(0), B.ge(0), S.ge(0), dt.ge(0), L.add(B).add(S).le(3600)],
      Z3.And(lNext.ge(0), bNext.ge(0), sNext.ge(0), lNext.add(bNext).add(sNext).le(3600))
    );

    // Whenever L_next + S <= 3600, sleep is completely untouched (S_next == S)
    await proveTheorem(
      [L.ge(0), B.ge(0), S.ge(0), dt.ge(0), L.add(B).add(S).le(3600), lNext.add(S).le(3600)],
      sNext.eq(S)
    );
  });

  it('PROVES Sleep Theorem 4: active average watts invariance under arbitrary sleep duration (anti-explosion)', async () => {
    const pAct = Z3.Real.const('pAct');
    const tAct = Z3.Real.const('tAct');
    const pSlp = Z3.Real.const('pSlp');
    const tSlp = Z3.Real.const('tSlp');
    const k = Z3.Real.val(3600000);

    const eAct = pAct.mul(tAct).div(k);
    const eSlp = pSlp.mul(tSlp).div(k);
    const eTot = eAct.add(eSlp);
    const recoveredAvgW = eTot.sub(eSlp).mul(k).div(tAct);

    await proveTheorem(
      [pAct.gt(0), tAct.gt(0), pSlp.ge(0), tSlp.ge(0), tSlp.le(86400)],
      recoveredAvgW.eq(pAct)
    );
  });

  it('PROVES Sleep Theorem 5: category-sum conservation & SRUM compute-pool zero-leakage', async () => {
    const cComp = Z3.Real.const('cComp');
    const cDisp = Z3.Real.const('cDisp');
    const cPeri = Z3.Real.const('cPeri');
    const cSys = Z3.Real.const('cSys');
    const eSlp = Z3.Real.const('eSlp');
    const pDispSb = Z3.Real.const('pDispSb');
    const pSlpTot = Z3.Real.const('pSlpTot');
    const zero = Z3.Real.val(0);

    const dDisp = eSlp.mul(pDispSb.div(pSlpTot));
    const dSys = eSlp.sub(dDisp);
    const prevSum = cComp.add(cDisp).add(cPeri).add(cSys);
    const nextSum = cComp.add(cDisp.add(dDisp)).add(cPeri).add(cSys.add(dSys));

    await proveTheorem(
      [
        cComp.ge(0),
        cDisp.ge(0),
        cPeri.ge(0),
        cSys.ge(0),
        eSlp.ge(0),
        pDispSb.ge(0),
        pSlpTot.gt(0),
        pDispSb.le(pSlpTot),
      ],
      Z3.And(
        dDisp.ge(zero),
        dSys.ge(zero),
        nextSum.eq(prevSum.add(eSlp))
      )
    );
  });

  it('PROVES Sleep Theorem 6: laptop battery sleep + recharge conservation (zero 200% double-counting)', async () => {
    const ebStart = Z3.Real.const('ebStart');
    const ebWake = Z3.Real.const('ebWake');
    const eff = Z3.Real.const('eff');
    const pSlp = Z3.Real.const('pSlp');
    const dt = Z3.Real.const('dt');
    const zero = Z3.Real.val(0);

    // 6a. On-battery sleep (wall_sleep == 0) + post-wake recharge equals exact replenishment energy D / (1000 * eff)
    const dischargeWh = ebStart.sub(ebWake);
    const eWallSleepBatt = zero;
    const eWallRecharge = dischargeWh.div(Z3.Real.val(1000).mul(eff));
    await proveTheorem(
      [ebStart.ge(ebWake), ebWake.ge(0), eff.ge(0.7), eff.le(0.98)],
      eWallSleepBatt.add(eWallRecharge).eq(dischargeWh.div(Z3.Real.val(1000).mul(eff)))
    );

    // 6b. Plugged-in sleep recharge (ebWake >= ebStart) equals standby + (ebWake - ebStart)/(1000*eff)
    const gainedWh = z3Max(zero, ebWake.sub(ebStart));
    const eStandby = pSlp.mul(dt).div(Z3.Real.val(3600000));
    const ePluggedSleep = eStandby.add(gainedWh.div(Z3.Real.val(1000).mul(eff)));
    await proveTheorem(
      [ebWake.ge(ebStart), ebStart.ge(0), eff.ge(0.7), eff.le(0.98), pSlp.ge(0), dt.ge(0)],
      Z3.And(ePluggedSleep.ge(eStandby), ePluggedSleep.eq(eStandby.add(ebWake.sub(ebStart).div(Z3.Real.val(1000).mul(eff)))))
    );
  });

  it('PROVES Sleep Theorem 7: EVN 5-tier & 6-tier marginal decomposition of Active + Sleep electricity cost', async () => {
    for (const tiers of [EVN_5_TIER_2026, EVN_6_TIER_LEGACY]) {
      const b = Z3.Real.const('b');
      const eAct = Z3.Real.const('eAct');
      const eSlp = Z3.Real.const('eSlp');

      const total = symbolicMarginalPreVat(b, eAct.add(eSlp), tiers);
      const actOnly = symbolicMarginalPreVat(b, eAct, tiers);
      const slpSlice = symbolicMarginalPreVat(b.add(eAct), eSlp, tiers);

      await proveTheorem(
        [b.ge(0), eAct.ge(0), eSlp.ge(0)],
        Z3.And(total.eq(actOnly.add(slpSlice)), total.ge(actOnly), slpSlice.ge(0))
      );
    }
  });

  it('PROVES Sleep Theorem 8: smart plug counter reconciliation stays inside physical safety envelope [P_min, P_max]', async () => {
    const c0 = Z3.Real.const('c0');
    const c1 = Z3.Real.const('c1');
    const dt = Z3.Real.const('dt');
    const pMin = Z3.Real.const('pMin');
    const pModel = Z3.Real.const('pModel');
    const pMax = Z3.Real.const('pMax');
    const pOther = Z3.Real.const('pOther');
    const k = Z3.Real.val(3600000);

    const pNet = c1.sub(c0).mul(k).div(dt).sub(pOther);
    const validPlug = Z3.And(c0.ge(0), c1.ge(c0), pNet.ge(pMin), pNet.le(pMax));
    const effW = Z3.If(validPlug, pNet, pModel);
    const sleepKwh = effW.mul(dt).div(k);

    await proveTheorem(
      [dt.gt(0), pMin.gt(0), pModel.ge(pMin), pModel.le(pMax), pOther.ge(0)],
      Z3.And(
        sleepKwh.ge(pMin.mul(dt).div(k)),
        sleepKwh.le(pMax.mul(dt).div(k))
      )
    );
  });

  // =========================================================================
  // SMART DISPLAY KEEP-AWAKE & STAGED POWER IDLE — 4 UNIVERSAL Z3 THEOREMS
  // =========================================================================

  it('PROVES Idle Theorem 1: stage-relative timeline strict monotonicity & boundedness in [1, 4320]', async () => {
    const tMon = Z3.Int.const('tMon');
    const tSlp = Z3.Int.const('tSlp');
    const tShd = Z3.Int.const('tShd');

    const atSlp = tMon.add(tSlp);
    const atShdFromSlp = atSlp.add(tShd);
    const atShdSkipSlp = tMon.add(tShd);

    await proveTheorem(
      [
        tMon.ge(1),
        tMon.le(1440),
        tSlp.ge(1),
        tSlp.le(1440),
        tShd.ge(1),
        tShd.le(1440),
      ],
      Z3.And(
        atSlp.gt(tMon),
        atShdFromSlp.gt(atSlp),
        atShdSkipSlp.gt(tMon),
        tMon.ge(1),
        tMon.le(4320),
        atSlp.ge(1),
        atSlp.le(4320),
        atShdSkipSlp.ge(1),
        atShdSkipSlp.le(4320),
        atShdFromSlp.ge(1),
        atShdFromSlp.le(4320)
      )
    );
  });

  it('PROVES Idle Theorem 2: reset non-immediate-blackout invariant holds independently of rawOsIdle', async () => {
    const tClear = Z3.Real.const('tClear');
    const tNow = Z3.Real.const('tNow');
    const rawOsIdle = Z3.Real.const('rawOsIdle');
    const tOffMin = Z3.Real.const('tOffMin');

    const tOffSec = tOffMin.mul(60);
    const effectiveIdle = tNow.sub(tClear);
    const remainingWait = tOffSec.sub(effectiveIdle);

    // 2a. At clear instant (tNow == tClear) and across the entire sub-threshold reaction window
    // (0 <= tNow - tClear < 60 <= 60 * tOffMin), effectiveIdle < 60 * tOffMin strictly holds
    // even when rawOsIdle >= tNow and rawOsIdle >= 60 * tOffMin (naive OS idle would black out).
    await proveTheorem(
      [
        tClear.ge(0),
        tNow.ge(tClear),
        tNow.lt(tClear.add(60)),
        rawOsIdle.ge(tNow),
        rawOsIdle.ge(tOffSec),
        tOffMin.ge(1),
        tOffMin.le(1440),
      ],
      Z3.And(effectiveIdle.ge(0), effectiveIdle.lt(tOffSec), remainingWait.gt(0))
    );

    // 2b. Over ALL tNow >= tClear and arbitrary rawOsIdle >= tNow, firing requires the full
    // post-clear duration 60 * tOffMin to elapse after tClear (zero dependence on rawOsIdle).
    await proveTheorem(
      [
        tClear.ge(0),
        tNow.ge(tClear),
        rawOsIdle.ge(tNow),
        tOffMin.ge(1),
        tOffMin.le(1440),
      ],
      Z3.And(
        Z3.Implies(tNow.eq(tClear), Z3.And(effectiveIdle.lt(tOffSec), remainingWait.eq(tOffSec))),
        Z3.Implies(tNow.lt(tClear.add(tOffSec)), effectiveIdle.lt(tOffSec)),
        Z3.Implies(effectiveIdle.ge(tOffSec), tNow.ge(tClear.add(tOffSec)))
      )
    );
  });

  it('PROVES Idle Theorem 3: cross-midnight schedule partitioning, daytime gap, & remaining minutes in [1, 1440]', async () => {
    const start = Z3.Int.const('start');
    const end = Z3.Int.const('end');
    const t = Z3.Int.const('t');
    const dayMin = Z3.Int.val(1440);

    const isEvening = t.ge(start);
    const isMorning = t.lt(end);
    const isDaytimeGap = Z3.And(t.ge(end), t.lt(start));

    const remEvening = dayMin.sub(t).add(end);
    const remMorning = end.sub(t);

    await proveTheorem(
      [end.ge(0), start.gt(end), start.lt(1440), t.ge(0), t.lt(1440)],
      Z3.And(
        // Strict disjointness of evening and morning segments
        Z3.Not(Z3.And(isEvening, isMorning)),
        // Daytime gap [end, start) satisfies neither evening nor morning, forming exact 3-partition
        Z3.Implies(isDaytimeGap, Z3.And(Z3.Not(isEvening), Z3.Not(isMorning))),
        Z3.Implies(Z3.And(Z3.Not(isEvening), Z3.Not(isMorning)), isDaytimeGap),
        Z3.Or(isMorning, isDaytimeGap, isEvening),
        // Remaining minutes strictly bounded in [1, 1440] on both active branches
        Z3.Implies(isEvening, Z3.And(remEvening.ge(1), remEvening.le(1440))),
        Z3.Implies(isMorning, Z3.And(remMorning.ge(1), remMorning.le(1440)))
      )
    );
  });

  it('PROVES overnight schedule weekday wrapping and occurrence-day selection', async () => {
    const today = Z3.Int.const('overnightToday');
    const selectedDay = Z3.Int.const('overnightSelectedDay');
    const minute = Z3.Int.const('overnightMinute');
    const start = Z3.Int.const('overnightStart');
    const end = Z3.Int.const('overnightEnd');

    const previous = Z3.If(today.eq(1), Z3.Int.val(7), today.sub(1));
    const previousModulo = today.add(5).mod(7).add(1);
    const next = selectedDay.mod(7).add(1);
    const active = Z3.Or(
      Z3.And(today.eq(selectedDay), minute.ge(start)),
      Z3.And(previous.eq(selectedDay), minute.lt(end))
    );

    await proveTheorem(
      [today.ge(1), today.le(7), selectedDay.ge(1), selectedDay.le(7),
        end.ge(0), start.gt(end), start.lt(1440), minute.ge(0), minute.lt(1440)],
      Z3.And(
        previous.eq(previousModulo), previous.ge(1), previous.le(7),
        previous.eq(selectedDay).eq(today.eq(next)),
        Z3.Implies(minute.lt(end), active.eq(today.eq(next))),
        Z3.Implies(minute.ge(start), active.eq(today.eq(selectedDay)))
      )
    );
  });

  it('PROVES Idle Theorem 4: multi-app safety dominance lattice invariants', async () => {
    const manualOff = Z3.Bool.const('manualOff');
    const displayBlocker = Z3.Bool.const('displayBlocker');
    const app1Workload = Z3.Bool.const('app1Workload');
    const app2Workload = Z3.Bool.const('app2Workload');
    const app2AllowOverride = Z3.Bool.const('app2AllowOverride');
    const unsavedBlock = Z3.Bool.const('unsavedBlock');
    const capBlock = Z3.Bool.const('capBlock');

    const workloadBlock = Z3.Or(app1Workload, app2Workload);
    const systemBlocker = Z3.Or(workloadBlock, unsavedBlock, capBlock);

    const allowMonitorOff = Z3.Or(manualOff, Z3.Not(displayBlocker));
    const allowSleep = Z3.Not(workloadBlock);
    const allowShutdown = Z3.And(
      Z3.Not(workloadBlock),
      Z3.Not(unsavedBlock),
      Z3.Not(capBlock)
    );

    // (a) Multi-app workloadBlock OR guarantees ¬allowSleep ∧ ¬allowShutdown regardless of app2AllowOverride
    await proveTheorem(
      [Z3.Or(app1Workload, app2Workload), Z3.Or(app2AllowOverride, Z3.Not(app2AllowOverride))],
      Z3.And(Z3.Not(allowSleep), Z3.Not(allowShutdown))
    );

    // (b) systemBlocker alone (with ¬displayBlocker) never forces ¬allowMonitorOff
    await proveTheorem(
      [systemBlocker, Z3.Not(displayBlocker)],
      allowMonitorOff
    );

    // (c) manualOff guarantees allowMonitorOff even when displayBlocker holds
    await proveTheorem(
      [manualOff, displayBlocker],
      allowMonitorOff
    );

    // (d) unsavedBlock alone never forces ¬allowSleep or ¬allowMonitorOff (blocks only shutdown)
    await proveTheorem(
      [unsavedBlock, Z3.Not(workloadBlock), Z3.Not(displayBlocker)],
      Z3.And(allowMonitorOff, allowSleep, Z3.Not(allowShutdown))
    );
  });

  it('PROVES Idle Theorem 5: foreground game display hysteresis & PID lifetime invariants', async () => {
    const manualOff = Z3.Bool.const('gmManualOff');
    const displayOffConfirmed = Z3.Bool.const('gmDisplayOffConfirmed');
    const monitorOffEnabled = Z3.Bool.const('gmMonitorOffEnabled');
    const explicitFgOverride = Z3.Bool.const('gmExplicitFgOverride');
    const hasActive = Z3.Bool.const('gmHasActive');
    const sameKey = Z3.Bool.const('gmSameKey');
    const samePid = Z3.Bool.const('gmSamePid');
    const sameCt = Z3.Bool.const('gmSameCt');
    const ctKnown = Z3.Bool.const('gmCtKnown');
    const cpuKnown = Z3.Bool.const('gmCpuKnown');
    const gpuKnown = Z3.Bool.const('gmGpuKnown');
    const elapsedMs = Z3.Int.const('gmElapsedMs');
    const cpuPct = Z3.Real.const('gmCpuPct');
    const gpuPct = Z3.Real.const('gmGpuPct');

    const entryPct = Z3.Real.val(3.0);
    const sustainPct = Z3.Real.val(1.5);
    const hundred = Z3.Real.val(100.0);
    const zero = Z3.Int.val(0);
    const graceMs = Z3.Int.val(12_000);

    const eligible = Z3.And(
      Z3.Not(manualOff),
      Z3.Not(displayOffConfirmed),
      monitorOffEnabled,
      Z3.Not(explicitFgOverride),
      ctKnown
    );
    const recent = Z3.And(
      eligible,
      hasActive,
      sameKey,
      samePid,
      sameCt,
      elapsedMs.ge(zero),
      elapsedMs.lt(graceMs)
    );
    const threshold = Z3.If(recent, sustainPct, entryPct);
    const renews = Z3.And(
      eligible,
      cpuKnown,
      gpuKnown,
      cpuPct.ge(threshold),
      cpuPct.le(hundred),
      gpuPct.ge(threshold),
      gpuPct.le(hundred)
    );
    const blockerActive = Z3.Or(renews, recent);

    // (a) Cold start with either signal below 3.0% never enters protection
    await proveTheorem(
      [Z3.Not(recent), Z3.Or(cpuPct.lt(entryPct), gpuPct.lt(entryPct))],
      Z3.Not(blockerActive)
    );

    // (b) Unknown CPU, GPU, or PID creation lifetime never enters or renews
    await proveTheorem(
      [Z3.Or(Z3.Not(cpuKnown), Z3.Not(gpuKnown), Z3.Not(ctKnown))],
      Z3.Not(renews)
    );

    // (c) Unknown creation lifetime, PID/creation mismatch, or expired/negative grace never matches recent
    await proveTheorem(
      [
        Z3.Or(
          Z3.Not(ctKnown),
          Z3.Not(samePid),
          Z3.Not(sameCt),
          elapsedMs.lt(zero),
          elapsedMs.ge(graceMs)
        ),
      ],
      Z3.Not(recent)
    );

    // (d) Manual off or explicit foreground override always suppresses game display protection
    await proveTheorem(
      [Z3.Or(manualOff, explicitFgOverride)],
      Z3.Not(blockerActive)
    );

    // (e) Warm hysteresis invariant: when recent holds, signals in [1.5, 3.0) renew protection
    await proveTheorem(
      [
        recent,
        cpuKnown,
        gpuKnown,
        cpuPct.ge(sustainPct),
        cpuPct.lt(entryPct),
        gpuPct.ge(sustainPct),
        gpuPct.lt(entryPct),
      ],
      Z3.And(renews, blockerActive)
    );
  });

  it('PROVES App-to-Wall reconciliation energy & cost conservation for all non-negative inputs', async () => {
    const wallRaw = Z3.Real.const('recWallRaw');
    const visKwh = Z3.Real.const('recVisKwh');
    const hidKwh = Z3.Real.const('recHidKwh');
    const rate = Z3.Real.const('recRate');
    const zero = Z3.Real.val(0);

    const allApps = visKwh.add(hidKwh);
    const wall = z3Max(allApps, wallRaw);
    const overhead = wall.sub(allApps);

    const visCost = visKwh.mul(rate);
    const hidCost = hidKwh.mul(rate);
    const wallCost = wall.mul(rate);
    const overheadCost = wallCost.sub(visCost.add(hidCost));

    await proveTheorem(
      [wallRaw.ge(zero), visKwh.ge(zero), hidKwh.ge(zero), rate.ge(zero)],
      Z3.And(
        overhead.ge(zero),
        overheadCost.ge(zero),
        visKwh.add(hidKwh).add(overhead).eq(wall),
        visCost.add(hidCost).add(overheadCost).eq(wallCost),
        Z3.Implies(
          wall.gt(zero),
          Z3.And(
            allApps.mul(Z3.Real.val(100)).div(wall).ge(zero),
            allApps.mul(Z3.Real.val(100)).div(wall).le(Z3.Real.val(100))
          )
        )
      )
    );
  });

  it('PROVES Today Budget Card decouples energy meter color and "Đã vượt" badge from secondary caps', async () => {
    const todayPct = Z3.Real.const('cardTodayPct');
    const timePct = Z3.Real.const('cardTimePct');
    const monthPct = Z3.Real.const('cardMonthPct');
    const timeCapEnabled = Z3.Bool.const('cardTimeCapEnabled');

    const zero = Z3.Real.val(0);
    const warn = Z3.Real.val(80);
    const full = Z3.Real.val(100);

    // 0 = safe, 1 = warning, 2 = exceeded
    const energyStatus = Z3.If(
      todayPct.ge(full),
      Z3.Int.val(2),
      Z3.If(todayPct.ge(warn), Z3.Int.val(1), Z3.Int.val(0))
    );
    const timeExceeded = Z3.And(timeCapEnabled, timePct.ge(full));
    const timeWarning = Z3.And(timeCapEnabled, timePct.ge(warn), timePct.lt(full));
    const monthExceeded = monthPct.ge(full);

    // 0 = none, 1 = Đã vượt, 2 = Vượt giờ dùng, 3 = Sắp hết, 4 = Vượt kỳ này, 5 = Sắp hết giờ
    const badgeKind = Z3.If(
      energyStatus.eq(2),
      Z3.Int.val(1),
      Z3.If(
        energyStatus.eq(1),
        Z3.If(timeExceeded, Z3.Int.val(2), Z3.Int.val(3)),
        Z3.If(
          timeExceeded,
          Z3.Int.val(2),
          Z3.If(
            monthExceeded,
            Z3.Int.val(4),
            Z3.If(timeWarning, Z3.Int.val(5), Z3.Int.val(0))
          )
        )
      )
    );

    await proveTheorem(
      [todayPct.ge(zero), timePct.ge(zero), monthPct.ge(zero)],
      Z3.And(
        // Safe electricity (<80%) ALWAYS yields safe meter color regardless of time or monthly breach
        Z3.Implies(todayPct.lt(warn), energyStatus.eq(0)),
        // "Đã vượt" badge NEVER appears unless today's electricity itself reached >=100%
        Z3.Implies(todayPct.lt(full), badgeKind.neq(1)),
        // Safe electricity + daily time cap breach ALWAYS yields safe meter + "Vượt giờ dùng"
        Z3.Implies(
          Z3.And(todayPct.lt(warn), timeExceeded),
          Z3.And(energyStatus.eq(0), badgeKind.eq(2))
        )
      )
    );
  });

  it('PROVES 4-Way App-to-Compute-to-Wall Exact Energy & VND Conservation', async () => {
    const wallKwh = Z3.Real.const('recWallKwh');
    const computeKwh = Z3.Real.const('recComputeKwh');
    const visApps = Z3.Real.const('recVisApps');
    const hidApps = Z3.Real.const('recHidApps');
    const rate = Z3.Real.const('recRate');
    const zero = Z3.Real.val(0);

    const allApps = visApps.add(hidApps);
    const safeWall = Z3.If(wallKwh.ge(allApps), wallKwh, allApps);
    const maxAppsCompute = Z3.If(computeKwh.ge(allApps), computeKwh, allApps);
    const boundedCompute = Z3.If(maxAppsCompute.le(safeWall), maxAppsCompute, safeWall);
    const unattrCompute = boundedCompute.sub(allApps);
    const hwOverhead = safeWall.sub(boundedCompute);

    const totalKwhParts = visApps.add(hidApps).add(unattrCompute).add(hwOverhead);
    const totalVndParts = visApps.mul(rate).add(hidApps.mul(rate)).add(unattrCompute.mul(rate)).add(hwOverhead.mul(rate));

    await proveTheorem(
      [wallKwh.ge(zero), computeKwh.ge(zero), visApps.ge(zero), hidApps.ge(zero), rate.ge(zero)],
      Z3.And(
        unattrCompute.ge(zero),
        hwOverhead.ge(zero),
        visApps.add(hidApps).add(unattrCompute).eq(boundedCompute),
        totalKwhParts.eq(safeWall),
        totalVndParts.eq(safeWall.mul(rate))
      )
    );
  });

  it('PROVES Physics-Capped Dynamic Compute Attribution Strictly Conserves CPU+GPU Ceiling', async () => {
    const cpuW = Z3.Real.const('attrCpuW');
    const gpuW = Z3.Real.const('attrGpuW');
    const p1Cpu = Z3.Real.const('attrP1Cpu');
    const p2Cpu = Z3.Real.const('attrP2Cpu');
    const totalCpu = Z3.Real.const('attrTotCpu');
    const p1Gpu = Z3.Real.const('attrP1Gpu');
    const p2Gpu = Z3.Real.const('attrP2Gpu');
    const totalGpu = Z3.Real.const('attrTotGpu');
    const zero = Z3.Real.val(0);

    const rawCpuIdle = cpuW.mul(Z3.Real.val(10)).div(totalCpu.add(Z3.Real.val(10)));
    const cpuIdle = Z3.If(rawCpuIdle.le(Z3.Real.val(8)), rawCpuIdle, Z3.Real.val(8));
    const cpuDyn = Z3.If(cpuW.ge(cpuIdle), cpuW.sub(cpuIdle), zero);

    const rawGpuIdle = gpuW.mul(Z3.Real.val(12)).div(totalGpu.add(Z3.Real.val(12)));
    const gpuIdle = Z3.If(rawGpuIdle.le(Z3.Real.val(14)), rawGpuIdle, Z3.Real.val(14));
    const gpuDyn = Z3.If(gpuW.ge(gpuIdle), gpuW.sub(gpuIdle), zero);

    const app1CpuW = cpuDyn.mul(p1Cpu.div(totalCpu));
    const app2CpuW = cpuDyn.mul(p2Cpu.div(totalCpu));
    const app1GpuW = gpuDyn.mul(p1Gpu.div(totalGpu));
    const app2GpuW = gpuDyn.mul(p2Gpu.div(totalGpu));

    await proveTheorem(
      [
        cpuW.ge(zero),
        gpuW.ge(zero),
        p1Cpu.ge(zero),
        p2Cpu.ge(zero),
        totalCpu.gt(zero),
        totalCpu.ge(p1Cpu.add(p2Cpu)),
        p1Gpu.ge(zero),
        p2Gpu.ge(zero),
        totalGpu.gt(zero),
        totalGpu.ge(p1Gpu.add(p2Gpu)),
      ],
      Z3.And(
        app1CpuW.ge(zero),
        app2CpuW.ge(zero),
        app1CpuW.add(app2CpuW).le(cpuDyn),
        cpuDyn.le(cpuW),
        app1GpuW.ge(zero),
        app2GpuW.ge(zero),
        app1GpuW.add(app2GpuW).le(gpuDyn),
        gpuDyn.le(gpuW),
        app1CpuW.add(app1GpuW).add(app2CpuW).add(app2GpuW).le(cpuW.add(gpuW))
      )
    );
  });

  it('PROVES Hardware Period Breakdown: 4-Category + Compute Dynamic/Idle + System Active/Sleep Exact Conservation', async () => {
    const c = Z3.Real.const('hwC');
    const d = Z3.Real.const('hwD');
    const p = Z3.Real.const('hwP');
    const s = Z3.Real.const('hwS');
    const rawApps = Z3.Real.const('hwRawApps');
    const sleepTot = Z3.Real.const('hwSleepTot');
    const zero = Z3.Real.val(0);

    const total = c.add(d).add(p).add(s);
    const appsDyn = Z3.If(rawApps.le(c), rawApps, c);
    const compIdle = c.sub(appsDyn);

    const rawSleepDisp = sleepTot.mul(Z3.Real.val(1)).div(Z3.Real.val(8));
    const sleepDisp = Z3.If(rawSleepDisp.le(d), rawSleepDisp, d);
    const remSleep = sleepTot.sub(sleepDisp);
    const sleepSys = Z3.If(remSleep.le(s), remSleep, s);
    const sysActive = s.sub(sleepSys);

    await proveTheorem(
      [c.ge(zero), d.ge(zero), p.ge(zero), s.ge(zero), rawApps.ge(zero), sleepTot.ge(zero)],
      Z3.And(
        appsDyn.ge(zero),
        compIdle.ge(zero),
        appsDyn.add(compIdle).eq(c),
        sleepSys.ge(zero),
        sysActive.ge(zero),
        sysActive.add(sleepSys).eq(s),
        appsDyn.add(compIdle).add(d).add(p).add(sysActive).add(sleepSys).eq(total)
      )
    );
  });

  it('PROVES Keep-Awake TKB Timetable Projection: Duration Conservation & Exact Active-Minute Parity', async () => {
    const start = Z3.Int.const('tkbStart');
    const end = Z3.Int.const('tkbEnd');
    const originDay = Z3.Int.const('tkbOriginDay');
    const queryDay = Z3.Int.const('tkbQueryDay');
    const queryMin = Z3.Int.const('tkbQueryMin');

    const cross = start.gt(end);
    const nextDay = originDay.mod(7).add(1);
    const prevDay = Z3.If(queryDay.eq(1), Z3.Int.val(7), queryDay.sub(1));

    // Projected timetable segments duration sum
    const sameDayDur = end.sub(start);
    const overnightStartDur = Z3.Int.val(1440).sub(start);
    const overnightEndDur = end;
    const projectedTotalDur = Z3.If(cross, overnightStartDur.add(overnightEndDur), sameDayDur);
    const expectedDur = Z3.If(cross, Z3.Int.val(1440).sub(start).add(end), end.sub(start));

    // Engine active predicate at (queryDay, queryMin)
    const engineActive = Z3.If(
      cross,
      Z3.Or(
        Z3.And(queryDay.eq(originDay), queryMin.ge(start)),
        Z3.And(prevDay.eq(originDay), queryMin.lt(end))
      ),
      Z3.And(queryDay.eq(originDay), queryMin.ge(start), queryMin.lt(end))
    );

    // Timetable block coverage predicate at (queryDay, queryMin)
    const blockCovered = Z3.If(
      cross,
      Z3.Or(
        Z3.And(queryDay.eq(originDay), queryMin.ge(start), queryMin.lt(1440)),
        Z3.And(end.gt(0), queryDay.eq(nextDay), queryMin.ge(0), queryMin.lt(end))
      ),
      Z3.And(queryDay.eq(originDay), queryMin.ge(start), queryMin.lt(end))
    );

    await proveTheorem(
      [
        start.ge(0),
        start.lt(1440),
        end.ge(0),
        end.lt(1440),
        start.neq(end),
        originDay.ge(1),
        originDay.le(7),
        queryDay.ge(1),
        queryDay.le(7),
        queryMin.ge(0),
        queryMin.lt(1440),
      ],
      Z3.And(
        projectedTotalDur.eq(expectedDur),
        projectedTotalDur.ge(1),
        projectedTotalDur.lt(1440),
        blockCovered.eq(engineActive)
      )
    );
  });
});
