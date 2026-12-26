import { describe, expect, it } from 'vitest';
import { getHudMascot, shouldAnimateHudMascot } from '../src/lib/hudMascot';
import type { HudSceneId, PowerModeId } from '../src/types/telemetry';

describe('HUD mascot', () => {
  it.each<[HudSceneId, PowerModeId, string, number, number]>([
    ['standard', 'balanced', '', 0, 200],
    ['standard', 'freedom', '', 1, 125],
    ['standard', 'eco', 'Resolve', 2, 250],
    ['standard', 'ultra', '', 3, 400],
    ['game', 'eco', 'Premiere', 4, 125],
    ['render', 'ultra', 'Blender', 5, 160],
    ['render', 'freedom', 'Resolve', 6, 150],
    ['video', 'balanced', 'CapCut', 7, 250],
  ])('maps %s / %s / %s to row %i at %i ms', (scene, mode, app, row, frameMs) => {
    expect(getHudMascot(scene, mode, app)).toEqual({ activity: row === 6 ? 'edit' : scene, row, frameMs });
  });

  it.each([
    'DaVinci Resolve Studio 19', 'davinci-resolve', ' Adobe Premiere Pro.exe ',
    'AfterFX.EXE', 'Adobe After Effects 2025', 'after-effects', 'CapCut',
    '剪映专业版', 'Wondershare Filmora', 'VEGAS210.exe', 'Shotcut', 'Kdenlive',
    'Trình chỉnh sửa video',
  ])('selects editing for %s', (app) => {
    expect(getHudMascot('render', 'balanced', app).row).toBe(6);
  });

  it.each(['', 'Unresolved', 'Adobe Media Encoder', 'FFmpeg', 'Unity Editor', 'OBS'])(
    'keeps rendering for %s',
    (app) => {
      expect(getHudMascot('render', 'balanced', app).row).toBe(5);
    },
  );

  it('pauses mascot animation when HUD is idle or reduced motion is enabled, and animates on interaction/transitions', () => {
    expect(
      shouldAnimateHudMascot({
        awake: false,
        dragging: false,
        bannerVisible: false,
        transitioning: false,
      }),
    ).toBe(false);
    expect(
      shouldAnimateHudMascot({
        awake: true,
        dragging: false,
        bannerVisible: false,
        transitioning: false,
      }),
    ).toBe(true);
    expect(
      shouldAnimateHudMascot({
        awake: false,
        dragging: false,
        bannerVisible: true,
        transitioning: false,
      }),
    ).toBe(true);
    expect(
      shouldAnimateHudMascot({
        awake: false,
        dragging: false,
        bannerVisible: false,
        transitioning: true,
      }),
    ).toBe(true);
    expect(
      shouldAnimateHudMascot({
        awake: true,
        dragging: true,
        bannerVisible: true,
        transitioning: true,
        reducedMotion: true,
      }),
    ).toBe(false);
  });
});
