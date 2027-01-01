import { useEffect, useRef, useState } from 'react';
import type { WakeScheduleStatus } from '../types/telemetry';
import { SurfaceCard } from '../ui';

const unavailable: WakeScheduleStatus = {
  state: 'unavailable',
  dueTs: null,
  messageVi: 'Chưa xác nhận được trạng thái lịch trong Windows Task Scheduler.',
  canArm: false,
  canDisable: false,
};

export function WakeScheduleCard() {
  const [status, setStatus] = useState<WakeScheduleStatus | null>(null);
  const [localTime, setLocalTime] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const request = useRef({ editing: false, generation: 0 });

  useEffect(() => {
    const bridge = window.wattpulse;
    const read = bridge?.getWakeSchedule;
    if (!read) {
      setStatus(unavailable);
      return;
    }
    let open = true;
    let reading = false;
    async function refresh() {
      if (!read || reading || request.current.editing) return;
      reading = true;
      const generation = request.current.generation;
      const next = await read().catch(() => unavailable);
      reading = false;
      if (open && generation === request.current.generation) setStatus(next);
    }
    void refresh();
    const interval = window.setInterval(refresh, 10_000);
    return () => {
      open = false;
      window.clearInterval(interval);
    };
  }, []);

  async function update(value: string | null) {
    const bridge = window.wattpulse;
    if (!bridge?.updateWakeSchedule || request.current.editing) return;
    request.current.editing = true;
    request.current.generation += 1;
    setBusy(true);
    setError('');
    try {
      const next = await bridge.updateWakeSchedule(value);
      setStatus(next);
      setLocalTime('');
    } catch (failure) {
      setError(typeof failure === 'string' ? failure : 'Không thể cập nhật lịch đánh thức.');
      setStatus(await bridge.getWakeSchedule?.().catch(() => unavailable) ?? unavailable);
    } finally {
      request.current.editing = false;
      setBusy(false);
    }
  }

  const due = status?.dueTs == null ? null : new Date(status.dueTs);
  const armed = status?.state === 'armed' || status?.state === 'limited';
  const buttonClass = 'rounded-lg border border-white/15 px-3 py-2 text-sm disabled:opacity-40';
  return (
    <SurfaceCard padding="md" className="space-y-3">
      <h2 className="font-semibold">Lịch đánh thức máy</h2>
      <p className="text-sm">Một lịch, chạy một lần. Windows giữ lịch khi WattPulse đã thoát.</p>
      <p className="text-xs opacity-80">
        Chọn giờ địa phương hiện tại, cách ít nhất 1 phút và tối đa 30 ngày. Giờ đã lưu giữ nguyên
        thời điểm khi đổi múi giờ hoặc khi bạn tự đánh thức rồi cho máy ngủ lại.
      </p>
      <p className="text-xs opacity-80">
        Cần tài khoản còn đăng nhập, chế độ ngủ và hẹn giờ đánh thức được Windows cho phép trên nguồn điện hiện tại.
        Lịch không khởi động máy đã tắt, bật màn hình hoặc mở khóa.
      </p>
      <p role="status" className="text-sm">
        {status?.messageVi ?? 'Đang kiểm tra lịch đánh thức…'}
        {due && <> <time dateTime={due.toISOString()}>{due.toLocaleString('vi-VN')}</time></>}
      </p>
      <form className="flex flex-wrap items-end gap-2" onSubmit={(event) => {
        event.preventDefault();
        if (status?.canArm && localTime) void update(localTime);
      }}>
        <label className="grid gap-1 text-sm">
          Ngày và giờ đánh thức
          <input
            className="rounded-lg border border-white/15 bg-transparent px-3 py-2"
            type="datetime-local"
            required
            value={localTime}
            disabled={busy || !status?.canArm}
            onChange={(event) => setLocalTime(event.target.value)}
          />
        </label>
        <button className={buttonClass} type="submit" disabled={busy || !status?.canArm || !localTime}>
          {armed ? 'Thay lịch' : 'Đặt lịch'}
        </button>
        {status?.canDisable && <button
          className={buttonClass}
          type="button"
          disabled={busy}
          onClick={() => void update(null)}
        >Tắt lịch</button>}
      </form>
      {error && <p role="alert" className="text-sm">{error}</p>}
    </SurfaceCard>
  );
}
