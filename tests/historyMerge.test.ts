import { describe, expect, it } from 'vitest';
import { mergeHistoryUpdate } from '../src/lib/historyMerge';
import type { HistoryPayload } from '../src/types/telemetry';

function makePayload(
  overrides: Partial<HistoryPayload> = {}
): HistoryPayload {
  return {
    days: [],
    recentMinutes: [],
    appIcons: {},
    taskManagerSync: null,
    ...overrides,
  };
}

describe('mergeHistoryUpdate', () => {
  it('populates appIcons on initial state load', () => {
    const prev = makePayload();
    const initial = makePayload({
      appIcons: {
        chrome: 'data:image/png;base64,CHROME',
        opera: 'data:image/png;base64,OPERA',
      },
    });

    const next = mergeHistoryUpdate(prev, initial);
    expect(next.appIcons).toEqual({
      chrome: 'data:image/png;base64,CHROME',
      opera: 'data:image/png;base64,OPERA',
    });
  });

  it('preserves cached appIcons and reference identity when incremental update has empty appIcons', () => {
    const prev = makePayload({
      appIcons: {
        chrome: 'data:image/png;base64,CHROME',
        wattpulse: 'data:image/png;base64,WP',
      },
    });
    const incremental = makePayload({
      recentMinutes: [
        {
          ts: 1_700_000_000_000,
          label: '23:45',
          watts: 112.5,
          kwh: 0.0018,
          categoryWatts: { compute: 40, display: 45, peripheral: 5, system: 22.5 },
        },
      ],
      appIcons: {},
    });

    const next = mergeHistoryUpdate(prev, incremental);
    expect(next.recentMinutes).toHaveLength(1);
    expect(next.appIcons).toBe(prev.appIcons);
    expect(Object.keys(next.appIcons)).toEqual(['chrome', 'wattpulse']);
  });

  it('merges newly discovered delta icons without losing previously cached icons', () => {
    const prev = makePayload({
      appIcons: {
        chrome: 'data:image/png;base64,CHROME',
      },
    });
    const delta = makePayload({
      appIcons: {
        'black-myth-wukong': 'data:image/png;base64,BMW',
      },
    });

    const next = mergeHistoryUpdate(prev, delta);
    expect(next.appIcons).toEqual({
      chrome: 'data:image/png;base64,CHROME',
      'black-myth-wukong': 'data:image/png;base64,BMW',
    });
  });

  it('updates an existing icon entry when a newer delta provides the same key', () => {
    const prev = makePayload({
      appIcons: {
        chrome: 'data:image/png;base64,OLD',
        opera: 'data:image/png;base64,OPERA',
      },
    });
    const delta = makePayload({
      appIcons: {
        chrome: 'data:image/png;base64,NEW',
      },
    });

    const next = mergeHistoryUpdate(prev, delta);
    expect(next.appIcons).toEqual({
      chrome: 'data:image/png;base64,NEW',
      opera: 'data:image/png;base64,OPERA',
    });
  });
});
