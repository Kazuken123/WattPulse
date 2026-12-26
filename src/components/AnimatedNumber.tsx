import { useEffect, useRef, type CSSProperties } from 'react';
import { animate, useReducedMotion } from 'motion/react';
import { UI_EASE } from '../ui';

interface AnimatedNumberProps {
  value: number;
  formatter: (v: number) => string;
  className?: string;
  style?: CSSProperties;
  duration?: number;
}

export function AnimatedNumber({
  value,
  formatter,
  className = '',
  style,
  duration = 0.55,
}: AnimatedNumberProps) {
  const spanRef = useRef<HTMLSpanElement | null>(null);
  const prevValRef = useRef<number>(value);
  const reduceMotion = useReducedMotion();

  useEffect(() => {
    const el = spanRef.current;
    if (!el) return;

    const from = prevValRef.current;
    const to = Number.isFinite(value) ? value : 0;
    prevValRef.current = to;

    const formattedFrom = formatter(from);
    const formattedTo = formatter(to);
    // Skip 120Hz rAF animation entirely when displayed text didn't change (prevents idle CPU burn!)
    if (reduceMotion || formattedFrom === formattedTo || Math.abs(to - from) < 1e-6) {
      el.textContent = formattedTo;
      return;
    }

    const controls = animate(from, to, {
      duration: Math.min(duration, 0.3),
      ease: UI_EASE.expoOut,
      onUpdate: (latest) => {
        if (spanRef.current) {
          spanRef.current.textContent = formatter(latest);
        }
      },
    });

    return () => controls.stop();
  }, [value, formatter, duration, reduceMotion]);

  return (
    <span ref={spanRef} style={style} className={`font-tabular ${className}`}>
      {formatter(value)}
    </span>
  );
}
