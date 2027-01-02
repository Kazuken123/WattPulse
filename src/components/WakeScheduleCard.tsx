import { useEffect, useRef, useState } from 'react';
import type { WakeScheduleStatus } from '../types/telemetry';
import { SegmentedControl, SurfaceCard } from '../ui';

type Frequency = 'once' | 'daily' | 'weekdays';
const days = ['Thứ Hai', 'Thứ Ba', 'Thứ Tư', 'Thứ Năm', 'Thứ Sáu', 'Thứ Bảy', 'Chủ nhật'];
const everyDay = 0x7f;

const unavailable: WakeScheduleStatus = {
  state: 'unavailable',
  dueTs: null,
  messageVi: 'Chưa xác nhận được trạng thái lịch trong Windows Task Scheduler.',
  canArm: false,
  canDisable: false,
  recurringUntilTs: null,
};

export function WakeScheduleCard() {
  const [status, setStatus] = useState<WakeScheduleStatus | null>(null);
  const [localTime, setLocalTime] = useState('');
  const [frequency, setFrequency] = useState<Frequency>('once');
  const [weekdays, setWeekdays] = useState(0);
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

  async function update(value: string | null, repeatDays?: number) {
    const bridge = window.wattpulse;
    if (!bridge?.updateWakeSchedule || request.current.editing) return;
    request.current.editing = true;
    request.current.generation += 1;
    setBusy(true);
    setError('');
    try {
      const next = await bridge.updateWakeSchedule(value, repeatDays);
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
  const last = status?.recurringUntilTs == null ? null : new Date(status.recurringUntilTs);
  const armed = status?.state === 'armed' || status?.state === 'limited';
  const locked = busy || !status?.canArm;
  const repeatDays = frequency === 'daily' ? everyDay : frequency === 'weekdays' ? weekdays : undefined;
  const canSubmit = !locked && localTime !== '' && repeatDays !== 0;
  const buttonClass = 'rounded-lg border border-white/15 px-3 py-2 text-sm disabled:opacity-40';
  return (
    <SurfaceCard padding="md" className="space-y-3">
      <h2 className="font-semibold">Lịch đánh thức máy</h2>
      <p className="text-sm">Windows giữ lịch khi WattPulse đã thoát. Lịch đánh thức ưu tiên hơn tự động tắt máy.</p>
      <p className="text-xs opacity-80">
        Chọn giờ địa phương cách ít nhất 1 phút. Lịch lặp lưu các lần đánh thức trong 30 ngày tới.
        Lịch không tự gia hạn. Windows không chạy bù. Lịch lặp bỏ qua giờ bị trùng hoặc không tồn tại khi đổi giờ mùa hè.
        Đổi múi giờ sau khi lưu không dời các thời điểm đã đặt.
      </p>
      <p className="text-xs opacity-80">
        Cần tài khoản còn đăng nhập, chế độ ngủ và hẹn giờ đánh thức được Windows cho phép trên nguồn điện hiện tại.
        Lịch không khởi động máy đã tắt, bật màn hình hoặc mở khóa.
      </p>
      <p role="status" className="text-sm">
        {status?.messageVi ?? 'Đang kiểm tra lịch đánh thức…'}
        {due && <> <time dateTime={due.toISOString()}>{due.toLocaleString('vi-VN')}</time></>}
      </p>
      {last && <p className="text-xs opacity-80">
        Lần cuối trong lịch lặp <time dateTime={last.toISOString()}>{last.toLocaleString('vi-VN')}</time>
      </p>}
      <SegmentedControl<Frequency>
        value={frequency}
        onChange={(value) => {
          setFrequency(value);
          if (value === 'once' || frequency === 'once') setLocalTime('');
        }}
        options={[
          { value: 'once', label: 'Một lần' },
          { value: 'daily', label: 'Hằng ngày' },
          { value: 'weekdays', label: 'Chọn ngày' },
        ]}
        disabled={locked}
      />
      <form className="flex flex-wrap items-end gap-2" onSubmit={(event) => {
        event.preventDefault();
        if (canSubmit) void update(localTime, repeatDays);
      }}>
        {frequency === 'weekdays' && <fieldset disabled={locked} className="basis-full text-sm">
          <legend>Ngày đánh thức</legend>
          <div className="flex flex-wrap gap-3">
            {days.map((day, index) => (
              <label key={day} className="flex items-center gap-1">
                <input
                  type="checkbox"
                  checked={(weekdays & (1 << index)) !== 0}
                  onChange={() => setWeekdays((selected) => selected ^ (1 << index))}
                />
                {day}
              </label>
            ))}
          </div>
        </fieldset>}
        <label className="grid gap-1 text-sm">
          {frequency === 'once' ? 'Ngày và giờ đánh thức' : 'Giờ đánh thức'}
          <input
            className="rounded-lg border border-white/15 bg-transparent px-3 py-2"
            type={frequency === 'once' ? 'datetime-local' : 'time'}
            required
            value={localTime}
            disabled={locked}
            onChange={(event) => setLocalTime(event.target.value)}
          />
        </label>
        <button className={buttonClass} type="submit" disabled={!canSubmit}>
          {armed ? 'Thay lịch' : 'Đặt lịch'}
        </button>
        {status?.canDisable && <button
          className={buttonClass}
          type="button"
          disabled={busy}
          onClick={() => void update(null)}
        >Tắt lịch</button>}
      </form>
      <p className="text-xs opacity-80">
        Chưa hỗ trợ đánh thức sau một khoảng ngủ. WattPulse không thể xác nhận và lưu lịch kịp
        thời khi Windows bắt đầu ngủ hoặc khi WattPulse đã thoát.
      </p>
      <p className="text-xs opacity-80">
        Tắt lịch trước khi gỡ WattPulse. Khi gỡ, bản NSIS thử xóa lịch của tài khoản thực hiện.
        Gỡ bản MSI hoặc xóa tệp Portable có thể để lại lịch đánh thức đến khi hết hạn.
      </p>
      {error && <p role="alert" className="text-sm">{error}</p>}
    </SurfaceCard>
  );
}
