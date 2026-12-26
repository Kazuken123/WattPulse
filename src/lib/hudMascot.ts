import editorAliases from '../assets/hud-editors.json';
import type { HudSceneId, PowerModeId } from '../types/telemetry';

const activities = {
  balanced: { row: 0, frameMs: 200 },
  freedom: { row: 1, frameMs: 125 },
  eco: { row: 2, frameMs: 250 },
  ultra: { row: 3, frameMs: 400 },
  game: { row: 4, frameMs: 125 },
  render: { row: 5, frameMs: 160 },
  edit: { row: 6, frameMs: 150 },
  video: { row: 7, frameMs: 250 },
};

function isVideoEditor(appName: string): boolean {
  const name = appName.trim().toLowerCase()
    .replace(/\.exe$/, '')
    .replace(/[\s._-]/g, '')
    .replace(/[0-9]+$/, '');
  return editorAliases.includes(name);
}

export function getHudMascot(
  scene: HudSceneId,
  mode: PowerModeId,
  appName: string,
) {
  const activity = scene === 'render' && isVideoEditor(appName) ? 'edit' : scene;
  const sprite = activity === 'standard' ? activities[mode] : activities[activity];
  return { activity, ...(sprite ?? activities.balanced) } as const;
}

/**
 * Mascot animates during scene/mode transitions, Dynamic Island banners, or user interaction,
 * and rests on frame 0 when the HUD is idle to maintain zero idle background timer/CPU overhead.
 */
export function shouldAnimateHudMascot(state: {
  awake: boolean;
  dragging: boolean;
  bannerVisible: boolean;
  transitioning: boolean;
  reducedMotion?: boolean;
}): boolean {
  if (state.reducedMotion) return false;
  return state.awake || state.dragging || state.bannerVisible || state.transitioning;
}
