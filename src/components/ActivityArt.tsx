import { memo } from 'react';
import glyphs from '../assets/activity-glyphs.json';
import { hudActivities } from '../lib/hudMascot';
import './ActivityArt.css';

export const activityNames = ['Cân bằng', 'Tự do', 'Tiết kiệm', 'Siêu tiết kiệm', 'Chơi game', 'Render', 'Dựng video', 'Xem video'] as const;

const motions = Object.values(hudActivities).map(({ row, frameMs }) => ({
  backgroundPositionY: `${row * 100 / 7}%`,
  animationDuration: `${frameMs * 12}ms`,
}));

const paths = glyphs.map(lines => lines.map((line, y) =>
  Array.from({length: 9}, (_, x) => line & (256 >> x) ? `M${x} ${y}h1v1h-1z` : '').join('')
).join(''));

export const ActivityIcon = memo(function ActivityIcon({row, size = 18}: {row: number; size?: number}) {
  return (
    <svg width={size} height={size} viewBox="0 0 9 9" aria-hidden="true" fill="currentColor"
      shapeRendering="crispEdges" className="shrink-0">
      <path d={paths[row]} />
    </svg>
  );
});

// Background and actor are separate so only the small 28×16 sprite repaints.
// The scene stays mounted through sensor ticks, replaying just once per change.
export const ActivityArt = memo(function ActivityArt({row, animate, className = ''}: {
  row: number;
  animate: boolean;
  className?: string;
}) {
  return (
    <span aria-hidden="true" className={`activity-art ${className}`}
      style={{ backgroundPositionY: motions[row].backgroundPositionY }}>
      <span key={row} className={`activity-actor${animate ? ' activity-actor--play' : ''}`} style={motions[row]} />
    </span>
  );
});
