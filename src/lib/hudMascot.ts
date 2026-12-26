import editorAliases from '../assets/hud-editors.json';
import type { HudPreviewId, HudSceneId, PowerModeId } from '../types/telemetry';

export const hudActivities = {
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
  preview?: HudPreviewId | null,
) {
  const activity = scene === 'render' && isVideoEditor(appName) ? 'edit' : scene;
  const sprite = preview && preview !== 'standard'
    ? hudActivities[preview]
    : hudActivities[activity === 'standard' ? mode : activity];
  return { activity, ...(sprite ?? hudActivities.balanced) } as const;
}

export function shouldAnimateHudMascot(hudVisible: boolean, documentVisible: boolean): boolean {
  return hudVisible && documentVisible;
}
