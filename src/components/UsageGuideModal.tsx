import { useEffect, useRef, useState } from 'react';
import { hudActivities } from '../lib/hudMascot';
import { GUIDE_STEPS, type GuideDestination, type GuideStatus } from '../lib/tutorialGuide';
import { Button, ChoiceChip, Modal, UiIcon } from '../ui';
import { ActivityArt } from './ActivityArt';

interface GuideActions {
  onClose: (status: GuideStatus) => void;
  onJump: (target: GuideDestination) => void;
}

export function UsageGuideModal({ startIndex, onClose, onJump }: GuideActions & { startIndex: number | null }) {
  return (
    <Modal
      open={startIndex !== null}
      onClose={() => onClose('dismissed')}
      width={660}
      vars={{ radiusSm: '5px', radiusMd: '6px' }}
      className="ios-scroll relative flex max-h-[calc(100dvh-32px)] flex-col overflow-y-auto [&>div]:flex [&>div]:min-h-0 [&>div]:flex-col"
      title={
        <span className="flex flex-wrap items-center justify-between gap-2 pr-9">
          Hướng dẫn sử dụng &amp; HUD
          <span className="hidden text-[11.5px] font-normal text-[var(--text-secondary)] sm:inline" aria-hidden="true">
            ← → Chuyển bước · Esc Đóng
          </span>
        </span>
      }
    >
      {startIndex !== null && (
        <UsageGuidePage key={startIndex} startIndex={startIndex} onClose={onClose}
          onJump={(target) => { onClose('dismissed'); onJump(target); }} />
      )}
    </Modal>
  );
}

function UsageGuidePage({ startIndex, onClose, onJump }: GuideActions & { startIndex: number }) {
  const [index, setIndex] = useState(startIndex);
  const step = GUIDE_STEPS[index];
  const last = index === GUIDE_STEPS.length - 1;
  const row = hudActivities[step.scene].row;
  const chips = useRef<HTMLDivElement>(null);
  const content = useRef<HTMLDivElement>(null);

  useEffect(() => {
    content.current?.scrollTo(0, 0);
    const handleArrow = (event: KeyboardEvent) => {
      if (event.altKey || event.ctrlKey || event.metaKey || event.shiftKey || event.defaultPrevented) return;
      if (event.key !== 'ArrowLeft' && event.key !== 'ArrowRight') return;
      event.preventDefault();
      const next = index + (event.key === 'ArrowRight' ? 1 : -1);
      if (!GUIDE_STEPS[next]) return;
      setIndex(next);
      chips.current?.querySelectorAll('button')[next]?.focus();
    };
    document.addEventListener('keydown', handleArrow);
    return () => document.removeEventListener('keydown', handleArrow);
  }, [index]);

  return (
    <div data-activity={row} className="flex min-h-0 flex-col">
      <Button variant="ghost" size="icon" className="absolute right-4 top-5"
        aria-label="Đóng hướng dẫn" title="Đóng hướng dẫn" onClick={() => onClose('dismissed')}>
        <UiIcon name="close" size={17} />
      </Button>
      <div ref={chips} role="group" aria-label="Chọn bước hướng dẫn" className="grid grid-cols-5 gap-1.5">
        {GUIDE_STEPS.map(({ label, icon }, i) => (
          <ChoiceChip key={label} active={i === index} aria-current={i === index ? 'step' : undefined}
            aria-label={`Bước ${i + 1} · ${label}`} data-modal-initial-focus={i === index || undefined}
            onClick={() => setIndex(i)} title={label} className="min-w-0">
            <UiIcon name={icon} weight={i === index ? 'fill' : 'regular'} size={15} />
            <span className="hidden min-[620px]:inline">{label}</span>
          </ChoiceChip>
        ))}
      </div>

      <div ref={content} role="region" aria-label={step.title} tabIndex={0}
        className="ios-scroll mt-3 flex h-[410px] min-h-44 flex-col overflow-y-auto rounded-[6px]">
        <div className="flex items-center gap-4 rounded-[6px] border border-[var(--pixel-line)] bg-[var(--pixel-soft)] p-3">
          <div className="min-w-0 flex-1">
            <h3 aria-live="polite" aria-atomic="true" className="text-[16px] font-semibold">
              <span className="mb-1 block text-[11.5px] text-[var(--pixel-accent)]">Bước {index + 1} / {GUIDE_STEPS.length}</span>
              {step.title}
            </h3>
            <p className="mt-1 text-[12.5px] leading-relaxed">{step.summary}</p>
          </div>
          <div className="hidden w-32 shrink-0 min-[490px]:block">
            <ActivityArt row={row} animate />
          </div>
        </div>
        <dl className="flex flex-auto flex-col divide-y divide-[var(--border-hairline)] text-[12.5px] leading-relaxed">
          {step.details.map(({ label, text }) => (
            <div key={label} className="grid flex-auto content-center items-baseline gap-1 px-1 py-2.5 min-[540px]:grid-cols-[145px_1fr] min-[540px]:gap-4">
              <dt className="text-balance font-semibold">{label}</dt>
              <dd className="text-[var(--text-secondary)]">{text}</dd>
            </div>
          ))}
        </dl>
      </div>

      <div className="mt-1 flex flex-wrap gap-2">
        {step.links.map(({ target, label }) => (
          <Button key={target} variant="subtle" trailingIcon="arrow.right" onClick={() => onJump(target)}>{label}</Button>
        ))}
      </div>
      <div className="mt-4 flex flex-wrap items-center justify-between gap-2 border-t border-[var(--border-hairline)] pt-3">
        {last
          ? <Button variant="ghost" leadingIcon="history" onClick={() => setIndex(0)}>Xem lại</Button>
          : <Button variant="ghost" onClick={() => onClose('dismissed')}>Bỏ qua</Button>}
        <div className="flex flex-wrap gap-2">
          <Button leadingIcon="caret.left" disabled={index === 0} onClick={() => setIndex(index - 1)}>Quay lại</Button>
          <Button variant="primary" trailingIcon={last ? 'check' : 'caret.right'}
            onClick={() => last ? onClose('completed') : setIndex(index + 1)}>
            {last ? 'Hoàn tất' : 'Tiếp theo'}
          </Button>
        </div>
      </div>
    </div>
  );
}
