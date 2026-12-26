import { memo, useEffect, useId, useLayoutEffect, useMemo, useRef, useState } from 'react';
import type { DayRecord } from '../types/telemetry';
import {
  buildMonthCalendarGrid,
  formatDayStepperLabel,
  parseLocalDateKey,
} from '../lib/dailyHistory';
import { formatKwh, formatVnd } from '../lib/format';
import { Popover, UiIcon, type UiMotionPreset, type UiVars } from '../ui';

const WEEKDAY_HEADERS = ['T2', 'T3', 'T4', 'T5', 'T6', 'T7', 'CN'];
const DAY_OFFSETS: Record<string, number> = { ArrowLeft: -1, ArrowRight: 1, ArrowUp: -7, ArrowDown: 7 };

interface DayCalendarPickerProps {
  activeDateKey: string;
  todayKey: string;
  isViewingPastDay: boolean;
  days: DayRecord[];
  effectiveRateVndPerKwh: number;
  liveTodayKwh: number;
  liveTodayCostVnd: number;
  isOpen: boolean;
  onToggleOpen: () => void;
  onClose: () => void;
  onSelectDate: (dateKey: string) => void;
  onStepDay: (delta: -1 | 1) => void;
  motionPreset?: UiMotionPreset;
  vars?: UiVars;
}

export const DayCalendarPicker = memo(function DayCalendarPicker({
  activeDateKey,
  todayKey,
  isViewingPastDay,
  days,
  effectiveRateVndPerKwh,
  liveTodayKwh,
  liveTodayCostVnd,
  isOpen,
  onToggleOpen,
  onClose,
  onSelectDate,
  onStepDay,
  motionPreset = 'snappy',
  vars,
}: DayCalendarPickerProps) {
  const triggerRef = useRef<HTMLButtonElement>(null);
  const popupRef = useRef<HTMLDivElement>(null);
  const popupId = useId();
  const activeDt = useMemo(() => parseLocalDateKey(activeDateKey), [activeDateKey]);
  const todayDt = useMemo(() => parseLocalDateKey(todayKey), [todayKey]);

  const [viewYear, setViewYear] = useState(activeDt.getFullYear());
  const [viewMonth, setViewMonth] = useState(activeDt.getMonth());
  const [previewKey, setPreviewKey] = useState<string | null>(null);

  useEffect(() => {
    if (!isOpen) {
      setViewYear(activeDt.getFullYear());
      setViewMonth(activeDt.getMonth());
      setPreviewKey(null);
    }
  }, [isOpen, activeDt]);

  const stepperLabel = useMemo(
    () =>
      activeDateKey === todayKey
        ? activeDt.toLocaleDateString('vi-VN', { day: '2-digit', month: '2-digit', year: 'numeric' })
        : formatDayStepperLabel(activeDateKey, todayKey),
    [activeDateKey, todayKey, activeDt]
  );

  const canStepNextDay = activeDateKey < todayKey;
  const canStepNextMonth =
    viewYear < todayDt.getFullYear() ||
    (viewYear === todayDt.getFullYear() && viewMonth < todayDt.getMonth());

  const stepMonth = (delta: -1 | 1) => {
    const next = new Date(viewYear, viewMonth + delta, 1);
    const maxMonthStart = new Date(todayDt.getFullYear(), todayDt.getMonth(), 1);
    if (next > maxMonthStart) return;
    setViewYear(next.getFullYear());
    setViewMonth(next.getMonth());
    setPreviewKey(null);
  };

  const cells = useMemo(
    () =>
      isOpen
        ? buildMonthCalendarGrid({
            year: viewYear,
            monthIndex0: viewMonth,
            todayKey,
            days,
            effectiveRateVndPerKwh,
            liveTodayKwh,
            liveTodayCostVnd,
          })
        : [],
    [
      isOpen,
      viewYear,
      viewMonth,
      todayKey,
      days,
      effectiveRateVndPerKwh,
      liveTodayKwh,
      liveTodayCostVnd,
    ]
  );

  const selectedCellInGrid = useMemo(
    () => cells.find((c) => c.dateKey === activeDateKey) ?? null,
    [cells, activeDateKey]
  );
  const previewCell = cells.find((cell) => cell.dateKey === previewKey) ?? selectedCellInGrid;
  const tabStop = selectedCellInGrid ?? cells.find((cell) => cell.inCurrentMonth && !cell.isFuture);
  const selectDate = (date: string) => {
    onSelectDate(date);
    triggerRef.current?.focus({ preventScroll: true });
  };

  useLayoutEffect(() => {
    if (isOpen) {
      const raf = window.requestAnimationFrame(() => {
        popupRef.current
          ?.querySelector<HTMLButtonElement>('[aria-pressed="true"]')
          ?.focus({ preventScroll: true });
      });
      return () => window.cancelAnimationFrame(raf);
    }
  }, [isOpen]);

  return (
    <div className="relative shrink-0">
      <div className="inline-flex items-center gap-0.5 rounded-[12px] border border-[var(--ui-border)] bg-[var(--ui-surface)] p-[3px]">
        <button
          type="button"
          onClick={() => onStepDay(-1)}
          title="Xem ngày trước đó"
          className="h-[28px] w-[26px] rounded-[8px] flex items-center justify-center text-[var(--ui-text)] hover:bg-[var(--ui-surface-hover)] transition-colors cursor-pointer shrink-0"
        >
          <UiIcon name="caret.left" size={13} weight="bold" />
        </button>

        <button
          type="button"
          onClick={onToggleOpen}
          ref={triggerRef}
          aria-expanded={isOpen}
          aria-controls={isOpen ? popupId : undefined}
          aria-haspopup="dialog"
          title="Chọn ngày"
          className={`inline-flex items-center justify-center gap-1.5 min-w-[112px] h-[28px] rounded-[8px] px-2 text-[12px] font-semibold transition-colors cursor-pointer whitespace-nowrap shrink-0 ${
            isViewingPastDay || isOpen
              ? 'bg-[var(--ui-accent-fill)] text-white'
              : 'text-[var(--ui-text)] hover:bg-[var(--ui-surface-hover)]'
          }`}
        >
          <UiIcon name="timeframe.daily" size={13} weight="bold" />
          <span>{stepperLabel}</span>
          <UiIcon
            name="caret.down"
            size={11}
            weight="bold"
            rotate={isOpen ? 180 : 0}
          />
        </button>

        <button
          type="button"
          disabled={!canStepNextDay}
          onClick={() => onStepDay(1)}
          title="Xem ngày tiếp theo"
          className="h-[28px] w-[26px] rounded-[8px] flex items-center justify-center text-[var(--ui-text)] hover:bg-[var(--ui-surface-hover)] transition-colors disabled:opacity-35 disabled:cursor-not-allowed cursor-pointer shrink-0"
        >
          <UiIcon name="caret.right" size={13} weight="bold" />
        </button>
      </div>

      <Popover
        open={isOpen}
        anchorRef={triggerRef}
        contentRef={popupRef}
        onClose={(returnFocus) => {
          onClose();
          if (returnFocus) triggerRef.current?.focus({ preventScroll: true });
        }}
        id={popupId}
        role="dialog"
        ariaLabel="Chọn ngày"
        align="right"
        offset={8}
        width={312}
        maxWidth={324}
        estimatedWidth={312}
        estimatedHeight={356}
        maxHeight={420}
        motionPreset={motionPreset}
        vars={vars}
        className="p-3 space-y-2.5"
      >
        <div className="flex items-center justify-between gap-2">
          <div className="flex items-center gap-1">
            <button
              type="button"
              onClick={() => stepMonth(-1)}
              title="Tháng trước"
              className="h-7 w-7 rounded-[8px] border border-[var(--ui-border)] bg-[var(--ui-surface)] flex items-center justify-center text-[var(--ui-text)] hover:bg-[var(--ui-surface-hover)] transition-colors cursor-pointer"
            >
              <UiIcon name="caret.left" size={13} weight="bold" />
            </button>
            <span className="px-2 text-[13px] font-bold text-[var(--ui-text)] whitespace-nowrap">
              Tháng {viewMonth + 1}, {viewYear}
            </span>
            <button
              type="button"
              disabled={!canStepNextMonth}
              onClick={() => stepMonth(1)}
              title="Tháng sau"
              className="h-7 w-7 rounded-[8px] border border-[var(--ui-border)] bg-[var(--ui-surface)] flex items-center justify-center text-[var(--ui-text)] hover:bg-[var(--ui-surface-hover)] transition-colors disabled:opacity-35 disabled:cursor-not-allowed cursor-pointer"
            >
              <UiIcon name="caret.right" size={13} weight="bold" />
            </button>
          </div>

          <button
            type="button"
            onClick={() => selectDate(todayKey)}
            className="rounded-[8px] border border-[var(--ui-accent)]/40 bg-[var(--ui-accent-soft)] px-2 py-1 text-[11px] font-semibold text-[var(--ui-accent)] hover:brightness-110 transition-[filter] cursor-pointer whitespace-nowrap"
          >
            Hôm nay
          </button>
        </div>

        <div className="grid grid-cols-7 gap-1 text-center text-[10.5px] font-semibold text-[var(--ui-text-subtle)]">
          {WEEKDAY_HEADERS.map((w) => (
            <div key={w} className="py-0.5">
              {w}
            </div>
          ))}
        </div>

        <div className="grid grid-cols-7 gap-1" onMouseLeave={() => setPreviewKey(null)}>
          {cells.map((cell, index) => {
            const isSelected = cell.dateKey === activeDateKey;
            const tooltip = cell.isFuture
              ? `${cell.weekdayFull}, ${cell.fullDateLabel} · Chưa tới`
              : cell.hasData
                ? `${cell.weekdayFull}, ${cell.fullDateLabel} · ${formatKwh(cell.kwh, true)} · ${formatVnd(cell.costVnd)}`
                : `${cell.weekdayFull}, ${cell.fullDateLabel} · Chưa có dữ liệu`;

            return (
              <button
                key={cell.dateKey}
                type="button"
                disabled={cell.isFuture}
                title={tooltip}
                aria-label={tooltip}
                aria-pressed={isSelected}
                aria-current={cell.isToday ? 'date' : undefined}
                tabIndex={tabStop === cell ? 0 : -1}
                onFocus={() => setPreviewKey(cell.dateKey)}
                onMouseEnter={() => setPreviewKey(cell.dateKey)}
                onKeyDown={(event) => {
                  const offset = DAY_OFFSETS[event.key];
                  if (!offset) return;
                  event.preventDefault();
                  const next = event.currentTarget.parentElement?.children[index + offset];
                  if (next instanceof HTMLButtonElement) next.focus();
                }}
                onClick={() => selectDate(cell.dateKey)}
                className={`relative h-9 rounded-[9px] flex flex-col items-center justify-center font-mono-num text-[12px] transition-colors ${
                  cell.isFuture
                    ? 'opacity-30 cursor-not-allowed text-[var(--ui-text-subtle)]'
                    : isSelected
                      ? 'bg-[var(--ui-accent-fill)] text-white font-bold shadow-sm cursor-pointer'
                      : cell.isToday
                        ? 'ring-1 ring-inset ring-[var(--accent-cost)]/70 bg-[var(--accent-cost-soft)] text-[var(--accent-cost)] font-bold hover:brightness-110 cursor-pointer'
                        : cell.inCurrentMonth
                          ? cell.hasData
                            ? 'text-[var(--ui-text)] font-semibold hover:bg-[var(--ui-surface-hover)] cursor-pointer'
                            : 'text-[var(--ui-text-subtle)] hover:bg-[var(--ui-surface-hover)] hover:text-[var(--ui-text-muted)] cursor-pointer'
                          : 'text-[var(--ui-text-subtle)]/55 hover:bg-[var(--ui-surface-hover)] cursor-pointer'
                }`}
              >
                <span className="leading-none">{cell.dayOfMonth}</span>
                {cell.hasData && !cell.isFuture && (
                  <span
                    className={`absolute bottom-1 h-1 w-1 rounded-full ${
                      isSelected
                        ? 'bg-white'
                        : cell.isToday
                          ? 'bg-[var(--accent-cost)]'
                          : 'bg-[var(--cat-display)]'
                    }`}
                  />
                )}
              </button>
            );
          })}
        </div>

        <div className="pt-2 border-t border-[var(--ui-border)] flex items-center justify-between gap-2 text-[11.5px]">
          {previewCell ? (
            <>
              <span className="text-[var(--ui-text-muted)] truncate">
                {previewCell.isToday
                  ? `Hôm nay (${previewCell.fullDateLabel})`
                  : `${previewCell.weekdayFull}, ${previewCell.fullDateLabel}`}
              </span>
              {previewCell.isFuture ? (
                <span className="text-[var(--ui-text-subtle)] whitespace-nowrap shrink-0">
                  Chưa tới
                </span>
              ) : previewCell.hasData ? (
                <span className="font-mono-num whitespace-nowrap shrink-0">
                  <span className="text-[var(--cat-display)] font-semibold">
                    {formatKwh(previewCell.kwh, true)}
                  </span>
                  <span className="mx-1 text-[var(--ui-border-strong)]">·</span>
                  <span className="text-[var(--accent-cost)] font-bold">
                    {formatVnd(previewCell.costVnd)}
                  </span>
                </span>
              ) : (
                <span className="font-medium text-[var(--ui-text-subtle)] whitespace-nowrap shrink-0">
                  Chưa có dữ liệu
                </span>
              )}
            </>
          ) : (
            <span className="text-[var(--ui-text-subtle)]">
              Chọn ngày để xem mức tiêu thụ.
            </span>
          )}
        </div>
      </Popover>
    </div>
  );
});
