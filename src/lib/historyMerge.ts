import type { HistoryPayload } from '../types/telemetry';

/**
 * Merges an incoming incremental HistoryPayload into existing Dashboard state.
 * Preserves previously cached `appIcons` (keeping the same object reference when
 * the update contains no new icon deltas) so periodic history updates never wipe
 * icons or force unnecessary re-renders.
 */
export function mergeHistoryUpdate(
  prev: HistoryPayload,
  incoming: HistoryPayload
): HistoryPayload {
  const incomingIcons = incoming.appIcons;
  const hasIncomingIcons =
    incomingIcons != null && Object.keys(incomingIcons).length > 0;

  return {
    ...incoming,
    appIcons: hasIncomingIcons
      ? { ...prev.appIcons, ...incomingIcons }
      : prev.appIcons,
  };
}
