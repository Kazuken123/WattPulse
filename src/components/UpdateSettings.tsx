import { useEffect, useRef, useState } from 'react';
import { invoke, isTauri } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { Button, SurfaceCard, Switch } from '../ui';

type UpdateAction = 'check' | 'download' | 'restart' | 'later' | 'store';
interface UpdateStatus {
  channel: 'github' | 'store' | 'manual';
  currentVersion: string;
  phase: 'idle' | 'checking' | 'current' | 'available' | 'downloading' | 'ready' | 'installing';
  version: string | null;
  notes: string | null;
  downloaded: number;
  total: number | null;
  postponed: boolean;
  error: string | null;
}

export function useUpdates() {
  const [status, setStatus] = useState<UpdateStatus | null>(null);
  const [error, setError] = useState('');
  const [pending, setPending] = useState(false);
  const busy = useRef(false);
  useEffect(() => {
    if (!isTauri()) return;
    let active = true;
    let received = false;
    let dispose: (() => void) | undefined;
    void (async () => {
      try {
        dispose = await listen<UpdateStatus>('wattpulse:update', ({ payload }) => {
          received = true;
          if (active) setStatus(payload);
        });
        if (!active) {
          dispose();
          return;
        }
        const initial = await invoke<UpdateStatus>('updater_status');
        if (active && !received) setStatus(initial);
      } catch {
        if (active) setError('Không đọc được kênh cập nhật.');
      }
    })();
    return () => {
      active = false;
      dispose?.();
    };
  }, []);

  async function run(action: UpdateAction) {
    if (busy.current) return;
    busy.current = true;
    setPending(true);
    setError('');
    try {
      setStatus(await invoke<UpdateStatus>('updater_action', { action }));
    } catch (failure) {
      setError(typeof failure === 'string' ? failure : 'Không thể xử lý cập nhật. Hãy thử lại.');
    } finally {
      busy.current = false;
      setPending(false);
    }
  }
  return { status, error, pending, run };
}

export type Updates = ReturnType<typeof useUpdates>;

export function UpdateSettings({ updates, automatic, onAutomatic }: {
  updates: Updates;
  automatic: boolean;
  onAutomatic: (value: boolean) => void;
}) {
  const { status, error, pending, run } = updates;
  if (!status && !error) return null;
  const processing = pending || ['checking', 'downloading', 'installing'].includes(status?.phase ?? '');
  const message = error || status?.error;
  return (
    <SurfaceCard padding="md" className="space-y-3">
      <h2 className="text-[16px] font-semibold">Cập nhật WattPulse</h2>
      {status && <p className="text-sm">Phiên bản đang dùng {status.currentVersion}</p>}
      {status?.channel === 'store' && (
        <>
          <p className="text-sm text-[var(--text-secondary)]">
            Microsoft Store quản lý cập nhật theo cài đặt tự động của Store.
          </p>
          <Button disabled={pending} onClick={() => void run('store')}>Kiểm tra trong Microsoft Store</Button>
        </>
      )}
      {status?.channel === 'manual' && (
        <p className="text-sm text-[var(--text-secondary)]">
          Hãy dùng nguồn cài đặt hiện tại để cập nhật bản WattPulse này.
        </p>
      )}
      {status?.channel === 'github' && (
        <>
          <Switch label="Tự động kiểm tra cập nhật từ GitHub" checked={automatic} onChange={onAutomatic} />
          <p className="text-sm text-[var(--text-secondary)]">WattPulse chỉ tải và cài khi bạn chọn.</p>
          <div role="status" className="space-y-2 text-sm">
            {status.phase === 'checking' && <p>Đang kiểm tra cập nhật…</p>}
            {status.phase === 'current' && <p>Chưa có bản cập nhật mới.</p>}
            {status.version && <p>Bản cập nhật {status.version}{status.postponed ? ' · Đã hoãn' : ''}</p>}
            {status.phase === 'downloading' && <p>Đang tải và xác minh bản cập nhật…</p>}
            {status.phase === 'ready' && <p>Đã xác minh bản tải xuống. Hãy lưu công việc trước khi cài đặt.</p>}
            {status.phase === 'installing' && <p>Đang đóng WattPulse để cài đặt…</p>}
          </div>
          {status.phase === 'downloading' && (
            <progress aria-label="Tiến độ tải bản cập nhật" max={status.total ?? undefined}
              value={status.total ? status.downloaded : undefined} className="w-full" />
          )}
          {status.notes && (
            <details className="text-sm">
              <summary className="cursor-pointer">Ghi chú phát hành</summary>
              <p className="mt-2 max-h-48 overflow-auto whitespace-pre-wrap break-words">{status.notes}</p>
            </details>
          )}
          <div className="flex flex-wrap gap-2">
            <Button disabled={processing || status.phase === 'ready'} onClick={() => void run('check')}>
              Kiểm tra cập nhật
            </Button>
            {status.phase === 'available' && (
              <Button disabled={processing} onClick={() => void run('download')}>
                {status.error ? 'Thử tải lại' : 'Cập nhật ngay'}
              </Button>
            )}
            {status.phase === 'ready' && (
              <Button disabled={processing} onClick={() => void run('restart')}>
                {status.error ? 'Thử cài lại' : 'Cài đặt và khởi động lại'}
              </Button>
            )}
            {['available', 'ready'].includes(status.phase) && !status.postponed && (
              <Button disabled={processing} onClick={() => void run('later')}>Để sau</Button>
            )}
          </div>
        </>
      )}
      {message && <p role="alert" className="text-sm text-[var(--accent-danger)]">{message}</p>}
    </SurfaceCard>
  );
}
