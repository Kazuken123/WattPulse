import { isValidElement, type CSSProperties, type ReactNode } from 'react';
import { motion } from 'motion/react';
import {
  AppWindow,
  ArrowLeft,
  ArrowRight,
  ArrowsClockwise,
  ArrowsInSimple,
  BellRinging,
  Bluetooth,
  Buildings,
  CalendarBlank,
  CalendarDots,
  CaretDown,
  CaretLeft,
  CaretRight,
  ChartBar,
  ChartDonut,
  ChatCircleDots,
  Check,
  CheckCircle,
  Circuitry,
  Clock,
  ClockCounterClockwise,
  Code,
  Coins,
  Copy,
  Cpu,
  Desktop,
  DownloadSimple,
  Eye,
  EyeSlash,
  Fan,
  Fire,
  GameController,
  Gauge,
  GearSix,
  Globe,
  GraphicsCard,
  HardDrive,
  Headphones,
  Info,
  Key,
  Keyboard,
  Laptop,
  Leaf,
  Lightbulb,
  Lightning,
  ListBullets,
  LockSimple,
  MagnifyingGlass,
  Memory,
  Minus,
  Monitor,
  Moon,
  MoonStars,
  Mouse,
  PaintBrush,
  PlayCircle,
  Plug,
  PlugCharging,
  Plus,
  Pulse,
  ShieldCheck,
  ShieldSlash,
  SignOut,
  SlidersHorizontal,
  Snowflake,
  Square,
  Sun,
  SunHorizon,
  Trash,
  TrendUp,
  Usb,
  User,
  UsersThree,
  Warning,
  Webcam,
  X,
  type Icon as PhosphorIcon,
  type IconWeight,
} from '@phosphor-icons/react';
import type { AppCategoryId, PowerModeId } from '../types/telemetry';
import { UI_SPRING } from './motion';
import { cx, resolveUiStyle, type UiVars } from './tokens';

/**
 * Shared semantic icon registry for the entire WattPulse application.
 * Pages use icon names (`<UiIcon name="category.game" />` or `icon="mode.eco"`),
 * or extend/override icons without re-importing Phosphor icons in every view.
 */
export const UI_ICONS = {
  // Navigation
  'nav.overview': ChartBar,
  'nav.power': Leaf,
  'nav.hardware': Cpu,
  'nav.apps': AppWindow,
  'nav.settings': GearSix,

  // Power Modes
  'mode.freedom': Lightning,
  'mode.balanced': Gauge,
  'mode.eco': Leaf,
  'mode.ultra': MoonStars,

  // App Categories
  'category.game': GameController,
  'category.browser': Globe,
  'category.creative': PaintBrush,
  'category.dev': Code,
  'category.media': ChatCircleDots,
  'category.system': GearSix,

  // Hardware Component SubTypes
  'hw.cpu': Cpu,
  'hw.gpu': GraphicsCard,
  'hw.ram': Memory,
  'hw.storage': HardDrive,
  'hw.motherboard': Circuitry,
  'hw.cooling': Fan,
  'hw.monitor': Monitor,
  'hw.controller': GameController,
  'hw.keyboard': Keyboard,
  'hw.mouse': Mouse,
  'hw.audio': Headphones,
  'hw.rgb': Lightbulb,
  'hw.bluetooth': Bluetooth,
  'hw.webcam': Webcam,
  'hw.psu': PlugCharging,
  'hw.hub': Usb,
  'hw.default': Plug,

  // Metrics & Timeframes
  'metric.energy': Lightning,
  'metric.cost': Coins,
  'metric.time': Clock,
  'timeframe.today': SunHorizon,
  'timeframe.hourly': Clock,
  'timeframe.daily': CalendarBlank,
  'timeframe.month': CalendarDots,

  // Common UI & Actions
  'caret.down': CaretDown,
  'caret.left': CaretLeft,
  'caret.right': CaretRight,
  'arrow.left': ArrowLeft,
  'arrow.right': ArrowRight,
  check: Check,
  'check.circle': CheckCircle,
  plus: Plus,
  close: X,
  search: MagnifyingGlass,
  sync: ArrowsClockwise,
  shield: ShieldCheck,
  'shield.off': ShieldSlash,
  eye: Eye,
  'eye.off': EyeSlash,
  'theme.dark': Moon,
  'theme.light': Sun,
  sliders: SlidersHorizontal,
  trash: Trash,
  download: DownloadSimple,
  bell: BellRinging,
  play: PlayCircle,
  snowflake: Snowflake,
  history: ClockCounterClockwise,
  list: ListBullets,
  donut: ChartDonut,
  pulse: Pulse,
  fire: Fire,
  'trend.up': TrendUp,
  info: Info,
  snap: ArrowsInSimple,
  'app.fallback': AppWindow,
  'window.min': Minus,
  'window.max': Square,
  'window.close': X,

  // Enterprise & Access Control
  'enterprise.building': Buildings,
  'enterprise.user': User,
  'enterprise.users': UsersThree,
  'enterprise.lock': LockSimple,
  'enterprise.key': Key,
  'enterprise.signout': SignOut,
  'enterprise.desktop': Desktop,
  'enterprise.laptop': Laptop,
  'enterprise.copy': Copy,
  'enterprise.warning': Warning,
} as const satisfies Record<string, PhosphorIcon>;

export type BuiltinIconName = keyof typeof UI_ICONS;
export type IconName = BuiltinIconName | (string & {});
export type UiIconProp = IconName | PhosphorIcon | ReactNode;

const customIconRegistry: Record<string, PhosphorIcon> = {};

/**
 * Registers or overrides semantic icon keys at runtime so pages/plugins
 * can inherit and extend the shared icon registry cleanly.
 */
export function registerIcons(icons: Record<string, PhosphorIcon>): void {
  Object.assign(customIconRegistry, icons);
}

export function resolveIconComponent(name: IconName): PhosphorIcon {
  return (
    customIconRegistry[name] ??
    UI_ICONS[name as BuiltinIconName] ??
    UI_ICONS['hw.default']
  );
}

export interface PowerModeVisualMeta {
  iconName: BuiltinIconName;
  icon: PhosphorIcon;
  accentVar: string;
  shortSummary: string;
}

export const POWER_MODE_META: Record<PowerModeId, PowerModeVisualMeta> = {
  freedom: {
    iconName: 'mode.freedom',
    icon: UI_ICONS['mode.freedom'],
    accentVar: 'var(--cat-peripheral)',
    shortSummary: 'Hiệu năng tối đa · Không giới hạn',
  },
  balanced: {
    iconName: 'mode.balanced',
    icon: UI_ICONS['mode.balanced'],
    accentVar: 'var(--accent-energy)',
    shortSummary: 'Cân bằng tải · Tự nâng khi cần',
  },
  eco: {
    iconName: 'mode.eco',
    icon: UI_ICONS['mode.eco'],
    accentVar: 'var(--accent-cost)',
    shortSummary: 'Power Saver · Giảm tải nền',
  },
  ultra: {
    iconName: 'mode.ultra',
    icon: UI_ICONS['mode.ultra'],
    accentVar: 'var(--cat-display)',
    shortSummary: 'Tiết kiệm tối đa · Tạm dừng nền',
  },
};

export function getPowerModeMeta(mode: PowerModeId): PowerModeVisualMeta {
  return POWER_MODE_META[mode] ?? POWER_MODE_META.balanced;
}

const APP_CATEGORY_ICON_MAP: Record<AppCategoryId, BuiltinIconName> = {
  game: 'category.game',
  browser: 'category.browser',
  creative: 'category.creative',
  dev: 'category.dev',
  media: 'category.media',
  system: 'category.system',
};

export function getAppCategoryIconName(category: AppCategoryId): BuiltinIconName {
  return APP_CATEGORY_ICON_MAP[category] ?? 'category.system';
}

export function getAppCategoryIcon(category: AppCategoryId): PhosphorIcon {
  return resolveIconComponent(getAppCategoryIconName(category));
}

const HARDWARE_ICON_MAP: Record<string, BuiltinIconName> = {
  cpu: 'hw.cpu',
  gpu: 'hw.gpu',
  ram: 'hw.ram',
  storage: 'hw.storage',
  motherboard: 'hw.motherboard',
  cooling: 'hw.cooling',
  monitor: 'hw.monitor',
  controller: 'hw.controller',
  keyboard: 'hw.keyboard',
  mouse: 'hw.mouse',
  audio: 'hw.audio',
  rgb: 'hw.rgb',
  bluetooth: 'hw.bluetooth',
  webcam: 'hw.webcam',
  psu: 'hw.psu',
  hub: 'hw.hub',
};

export function getHardwareIconName(subType: string): BuiltinIconName {
  return HARDWARE_ICON_MAP[subType] ?? 'hw.default';
}

export function getHardwareIcon(subType: string): PhosphorIcon {
  return resolveIconComponent(getHardwareIconName(subType));
}

export type UiIconSize = 'xs' | 'sm' | 'md' | 'lg' | 'xl' | number;

const ICON_SIZE_PX: Record<Exclude<UiIconSize, number>, number> = {
  xs: 12,
  sm: 14,
  md: 16,
  lg: 18,
  xl: 20,
};

export function resolveIconSize(size: UiIconSize = 'md'): number {
  return typeof size === 'number' ? size : ICON_SIZE_PX[size];
}

export interface UiIconProps {
  name?: IconName;
  icon?: PhosphorIcon;
  size?: UiIconSize;
  weight?: IconWeight;
  color?: string;
  rotate?: number;
  spin?: boolean;
  className?: string;
  style?: CSSProperties;
  vars?: UiVars;
}

/**
 * Shared Icon primitive with consistent sizing, optional animated spring rotation
 * (e.g. dropdown carets), and CSS variable support.
 */
export function UiIcon({
  name,
  icon,
  size = 'md',
  weight = 'regular',
  color,
  rotate,
  spin = false,
  className,
  style,
  vars,
}: UiIconProps) {
  const IconComp = icon ?? (name ? resolveIconComponent(name) : UI_ICONS['hw.default']);
  const px = resolveIconSize(size);
  const mergedStyle = resolveUiStyle(vars, {
    ...(color ? { color } : {}),
    ...style,
  });

  if (rotate !== undefined) {
    return (
      <motion.span
        animate={{ rotate }}
        transition={UI_SPRING.snappy}
        style={mergedStyle}
        className={cx('inline-flex shrink-0 items-center justify-center', className)}
      >
        <IconComp size={px} weight={weight} />
      </motion.span>
    );
  }

  return (
    <IconComp
      size={px}
      weight={weight}
      style={mergedStyle}
      className={cx('shrink-0', spin && 'animate-spin', className)}
    />
  );
}

/**
 * Renders any flexible `UiIconProp` (registry string, Phosphor component, or ReactNode).
 */
export function renderUiIcon(
  input: UiIconProp | undefined,
  defaults?: {
    size?: UiIconSize;
    weight?: IconWeight;
    color?: string;
    className?: string;
  }
): ReactNode {
  if (input === undefined || input === null || typeof input === 'boolean') return null;
  if (typeof input === 'string') {
    return (
      <UiIcon
        name={input}
        size={defaults?.size}
        weight={defaults?.weight}
        color={defaults?.color}
        className={defaults?.className}
      />
    );
  }
  if (isValidElement(input)) {
    return input;
  }
  if (typeof input === 'function' || typeof input === 'object') {
    const Comp = input as PhosphorIcon;
    return (
      <UiIcon
        icon={Comp}
        size={defaults?.size}
        weight={defaults?.weight}
        color={defaults?.color}
        className={defaults?.className}
      />
    );
  }
  return input;
}

export interface IconBadgeProps {
  icon: UiIconProp;
  accent?: string;
  size?: 'xs' | 'sm' | 'md' | 'lg';
  weight?: IconWeight;
  active?: boolean;
  tintPercent?: number;
  className?: string;
  style?: CSSProperties;
  vars?: UiVars;
}

const ICON_BADGE_METRICS: Record<
  NonNullable<IconBadgeProps['size']>,
  { box: string; iconPx: number }
> = {
  xs: { box: 'size-6 rounded-[6px]', iconPx: 13 },
  sm: { box: 'size-7 rounded-[7px]', iconPx: 15 },
  md: { box: 'size-8 rounded-[8px]', iconPx: 17 },
  lg: { box: 'size-9 rounded-[10px]', iconPx: 19 },
};

/**
 * Shared tinted icon container (used in PowerModeMenu, AppCategoryChart,
 * HardwareView, and rich Select options).
 */
export function IconBadge({
  icon,
  accent = 'var(--ui-accent)',
  size = 'md',
  weight,
  active = false,
  tintPercent = 14,
  className,
  style,
  vars,
}: IconBadgeProps) {
  const m = ICON_BADGE_METRICS[size];
  return (
    <span
      className={cx('inline-flex shrink-0 items-center justify-center', m.box, className)}
      style={resolveUiStyle(vars, {
        background: `color-mix(in srgb, ${accent} ${tintPercent}%, transparent)`,
        color: accent,
        ...style,
      })}
    >
      {renderUiIcon(icon, {
        size: m.iconPx,
        weight: weight ?? (active ? 'fill' : 'duotone'),
      })}
    </span>
  );
}

export interface AppIconProps {
  src?: string;
  size?: 'sm' | 'md' | 'lg';
  className?: string;
  vars?: UiVars;
}

const APP_ICON_METRICS: Record<
  NonNullable<AppIconProps['size']>,
  { box: string; img: string; fallback: number }
> = {
  sm: { box: 'h-6 w-6 rounded-[6px]', img: 'h-[18px] w-[18px]', fallback: 15 },
  md: { box: 'h-8 w-8 rounded-lg', img: 'h-[22px] w-[22px]', fallback: 19 },
  lg: { box: 'h-9 w-9 rounded-[10px]', img: 'h-6 w-6', fallback: 21 },
};

/**
 * Shared Windows application icon with unified container & fallback icon.
 */
export function AppIcon({ src, size = 'md', className, vars }: AppIconProps) {
  const m = APP_ICON_METRICS[size];
  return (
    <span
      style={resolveUiStyle(vars)}
      className={cx(
        'shrink-0 flex items-center justify-center bg-[var(--ui-surface-subtle)]',
        m.box,
        className
      )}
    >
      {src ? (
        <img src={src} alt="" className={cx(m.img, 'object-contain')} draggable={false} />
      ) : (
        <UiIcon
          name="app.fallback"
          size={m.fallback}
          weight="duotone"
          className="text-[var(--ui-text-muted)]"
        />
      )}
    </span>
  );
}
