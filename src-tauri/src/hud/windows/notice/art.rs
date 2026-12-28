//! Corner-peeking half-body chibi stance for WattPulse's blue/white robot cat.
//! Matches the exact bottom-right hand-drawn pose: only the oversized boxy-rounded
//! head and upper half of the compact body emerge right at the bottom-right screen
//! corner (no feet), short stubby right paw gripping the right screen edge, short
//! stubby left paw holding and wavering along with a chunky pixel-art angled sign
//! extending to the left.
use super::*;
use crate::hud::{scene::ease_in_out_cubic, HudMascot};
use windows::Win32::Graphics::GdiPlus::{
    GdipRotateWorldTransform, GdipTranslateWorldTransform, TextRenderingHintAntiAlias,
};

pub(super) const WIDTH: f32 = 428.;
pub(super) const HEIGHT: f32 = 236.;
pub(super) const ENTER: u64 = 1320;
const EXIT: u64 = 480;
const FRAME: u64 = 25;

pub(super) const BOARD_W: f32 = 267.;
pub(super) const BOARD_H: f32 = 114.;
// Grip point on the chunky pixel-art handheld handle at the board's bottom-right,
// aligned with the cat's left shoulder so the short stubby left paw wavers with the sign.
const BOARD_GRIP: (f32, f32) = (252., 138.);
const BOARD_REST: (f32, f32) = (310., 196.);
const TILT_REST: f32 = -11.5;

// Rest top-left of the 26x19 (104x76 DIP) broad boxy-rounded robot-cat head,
// tucked tightly against the bottom-right screen corner with only the compact upper half-body visible.
const HEAD_REST: (f32, f32) = (310., 118.);
// Short right paw grips the right edge of the work area right beside the cat's right shoulder.
const RIGHT_PAW_Y: f32 = 206.;
const UNIT: f32 = 4.0;
// Pixel-art block size for the sign board frame, bevels, rivets and ribbed handle.
const PX: f32 = 3.0;

#[derive(Debug, Clone, Copy)]
pub(super) struct Pose {
    pub ready: bool,
    pub alpha: f32,
    pub next_ms: u64,
    head: (f32, f32),
    body_shift: (f32, f32),
    right_paw_y: f32,
    board_anchor: (f32, f32),
    board_scale: f32,
    board_alpha: f32,
    tilt: f32,
    holding: f32,
    ear_bounce: f32,
    blink: bool,
    wink: bool,
    effort: bool,
    spark: u8,
    look: f32,
}

fn key(ms: u64, keys: &[(u64, f32)]) -> f32 {
    for pair in keys.windows(2) {
        let [(a, from), (b, to)] = [pair[0], pair[1]];
        if ms < b {
            let t = ms.saturating_sub(a) as f32 / (b - a) as f32;
            return lerp_f32(from, to, ease_in_out_cubic(t));
        }
    }
    keys.last().unwrap().1
}

impl Pose {
    pub(super) fn at(ms: u64, exit: u64, animated: bool, urgent: bool) -> Option<Self> {
        let mut p = Self {
            ready: true,
            alpha: 1.,
            next_ms: exit,
            head: HEAD_REST,
            body_shift: (0., 0.),
            right_paw_y: RIGHT_PAW_Y,
            board_anchor: BOARD_REST,
            board_scale: 1.,
            board_alpha: 1.,
            tilt: TILT_REST,
            holding: 1.,
            ear_bounce: 0.,
            blink: false,
            wink: false,
            effort: false,
            spark: 0,
            look: 0.,
        };
        if !animated {
            return (ms < exit).then_some(p);
        }
        if ms >= exit + EXIT {
            return None;
        }
        p.next_ms = ms + FRAME;

        if urgent && ms < ENTER {
            // Urgent budget alerts are immediately legible and interactive on frame 0.
            // Only the corner-peeking mascot springs up into its supporting pose.
            p.head.1 = key(
                ms,
                &[(0, HEAD_REST.1 + 18.), (165, HEAD_REST.1 - 7.), (340, HEAD_REST.1)],
            );
            p.head.0 = key(
                ms,
                &[(0, HEAD_REST.0 + 8.), (170, HEAD_REST.0 - 3.), (340, HEAD_REST.0)],
            );
            p.body_shift.1 = key(ms, &[(0, 10.), (170, -3.), (340, 0.)]);
            p.ear_bounce = key(ms, &[(0, 3.), (150, -3.), (310, 0.)]);
            p.blink = (230..310).contains(&ms);
            p.spark = match ms {
                60..=320 => 2,
                321..=680 => 3,
                _ => 0,
            };
            p.next_ms = if ms < 360 {
                ms + FRAME
            } else if ms < 700 {
                700
            } else {
                ENTER
            };
        } else if ms < ENTER {
            p.ready = false;
            // Act 1 (0..360ms): Broad head peeks up from the bottom-right corner as the short
            //   right paw hooks onto the right edge, then dips into an anticipation crouch.
            // Act 2 (360..1040ms): Cat springs up and swings the angled pixel-art sign out to
            //   the left with natural arc overshoot.
            // Act 3 (1040..1320ms): Elastic settle into the corner half-body pose + proud wink.
            p.right_paw_y = key(
                ms,
                &[(0, HEIGHT + 24.), (90, HEIGHT + 14.), (220, RIGHT_PAW_Y)],
            );
            p.head.0 = key(
                ms,
                &[
                    (0, 328.),
                    (220, 316.),
                    (400, 320.),
                    (520, 316.),
                    (810, 306.),
                    (1040, 312.),
                    (ENTER, HEAD_REST.0),
                ],
            );
            p.head.1 = key(
                ms,
                &[
                    (20, HEIGHT + 12.),
                    (225, 124.),
                    (320, 130.),
                    (465, 142.),
                    (790, 108.),
                    (1010, 122.),
                    (1180, 116.),
                    (ENTER, HEAD_REST.1),
                ],
            );
            p.body_shift.0 = key(
                ms,
                &[
                    (0, 6.),
                    (250, 2.),
                    (465, 4.),
                    (800, -3.),
                    (1060, 1.),
                    (ENTER, 0.),
                ],
            );
            p.body_shift.1 = key(
                ms,
                &[
                    (0, 12.),
                    (240, 2.),
                    (465, -4.),
                    (800, 3.),
                    (1060, -1.),
                    (ENTER, 0.),
                ],
            );
            p.ear_bounce = key(
                ms,
                &[
                    (0, 3.),
                    (205, -3.),
                    (320, 1.),
                    (465, 3.),
                    (770, -3.),
                    (990, 1.),
                    (ENTER, 0.),
                ],
            );
            p.holding = key(ms, &[(0, 0.), (370, 0.), (520, 1.)]);
            p.board_alpha = key(ms, &[(0, 0.), (430, 0.), (565, 1.)]);
            p.board_scale = key(
                ms,
                &[
                    (0, 0.76),
                    (450, 0.76),
                    (810, 1.035),
                    (1040, 0.992),
                    (ENTER, 1.0),
                ],
            );
            p.board_anchor.0 = key(
                ms,
                &[
                    (0, 346.),
                    (450, 338.),
                    (810, BOARD_REST.0 - 6.),
                    (1040, BOARD_REST.0 + 2.),
                    (ENTER, BOARD_REST.0),
                ],
            );
            p.board_anchor.1 = key(
                ms,
                &[
                    (0, HEIGHT + 24.),
                    (450, HEIGHT + 14.),
                    (810, BOARD_REST.1 - 10.),
                    (1040, BOARD_REST.1 + 3.),
                    (ENTER, BOARD_REST.1),
                ],
            );
            p.tilt = key(
                ms,
                &[
                    (0, -30.),
                    (450, -27.),
                    (810, -7.2),
                    (1040, -12.8),
                    (ENTER, TILT_REST),
                ],
            );
            p.effort = (410..735).contains(&ms);
            p.blink = (290..375).contains(&ms);
            p.look = if ms < 400 {
                -2.
            } else if (740..1020).contains(&ms) {
                -1.
            } else {
                0.
            };
        } else {
            // Living idle hold: the sign & the cat's holding hand waver together in a clear,
            // playful rhythm while the right paw stays anchored to the screen edge and the
            // head/torso gently sway in phase with the hand!
            let hold_ms = ms.min(exit) - ENTER;
            let phase = hold_ms as f32 * std::f32::consts::TAU / 2600.;
            let wave = phase.sin();
            let sway_x = (phase * 0.5).sin();
            p.tilt = TILT_REST + 2.6 * wave;
            p.board_anchor.0 = BOARD_REST.0 - 2.4 * wave + 1.0 * sway_x;
            p.board_anchor.1 = BOARD_REST.1 - 3.6 * wave;
            p.head.0 = HEAD_REST.0 - 1.2 * wave;
            p.head.1 = HEAD_REST.1 - 2.2 * (phase - 0.35).sin();
            p.body_shift.0 = -0.8 * wave;
            p.body_shift.1 = -0.9 * (phase - 0.5).sin();
            let twitch = hold_ms % 2800;
            p.ear_bounce = if (1450..1620).contains(&twitch) { -2.0 } else { 0.0 };
            p.look = if (950..1850).contains(&hold_ms) { -2. } else { 0. };
            p.blink = (3250..3380).contains(&ms) || (5950..6080).contains(&ms);
            p.next_ms = (ms + 40).min(exit);
        }

        if !urgent {
            p.wink = (1060..1620).contains(&ms);
            p.spark = match ms {
                920..=1080 => 1,
                1081..=1480 => 2,
                1481..=1740 => 3,
                1741..=1920 => 4,
                _ => 0,
            };
        } else if ms >= ENTER {
            let pulse = (ms - ENTER) % 2400;
            p.spark = if pulse < 320 { 2 } else { 0 };
        }

        if ms >= exit {
            let t = ms - exit;
            p.ready = false;
            p.next_ms = ms + FRAME;
            // Quick upward anticipation nudge, then tuck board & slide smoothly under the corner.
            p.tilt = key(t, &[(0, TILT_REST), (85, -8.5), (420, -28.)]);
            p.board_anchor.0 = key(t, &[(0, BOARD_REST.0), (85, BOARD_REST.0 - 2.), (420, 346.)]);
            p.board_anchor.1 = key(
                t,
                &[(0, BOARD_REST.1), (85, BOARD_REST.1 - 5.), (420, HEIGHT + 28.)],
            );
            p.board_scale = key(t, &[(0, 1.0), (90, 1.01), (420, 0.78)]);
            p.head.0 = key(t, &[(0, HEAD_REST.0), (100, HEAD_REST.0 + 2.), (440, 330.)]);
            p.head.1 = key(
                t,
                &[(0, HEAD_REST.1), (85, HEAD_REST.1 - 4.), (440, HEIGHT + 18.)],
            );
            p.right_paw_y = key(t, &[(0, RIGHT_PAW_Y), (240, RIGHT_PAW_Y), (460, HEIGHT + 22.)]);
            p.blink = t > 110;
            p.alpha = key(t, &[(0, 1.), (210, 1.), (EXIT, 0.)]);
        }

        Some(p)
    }

    pub(super) fn board_to_canvas(self, bx: f32, by: f32) -> (f32, f32) {
        let (s, c) = self.tilt.to_radians().sin_cos();
        let rx = (bx - BOARD_GRIP.0) * self.board_scale;
        let ry = (by - BOARD_GRIP.1) * self.board_scale;
        (
            self.board_anchor.0 + rx * c - ry * s,
            self.board_anchor.1 + rx * s + ry * c,
        )
    }

    pub(super) fn hit(self, x: f32, y: f32) -> Option<Action> {
        if !self.ready || self.board_scale <= 0.1 {
            return None;
        }
        let (s, c) = self.tilt.to_radians().sin_cos();
        let dx = x - self.board_anchor.0;
        let dy = y - self.board_anchor.1;
        let bx = BOARD_GRIP.0 + (dx * c + dy * s) / self.board_scale;
        let by = BOARD_GRIP.1 + (-dx * s + dy * c) / self.board_scale;
        hit(bx, by)
    }

    #[cfg(test)]
    pub(super) fn action_center(self, action: Action) -> (f32, f32) {
        let r = match action {
            Action::Close => CROSS,
            Action::Open => OPEN,
            Action::Dismiss => MUTE,
        };
        self.board_to_canvas(r.X + r.Width * 0.5, r.Y + r.Height * 0.5)
    }
}

const OPEN: RectF = rect(16., 80., 114., 22.);
const MUTE: RectF = rect(137., 80., 114., 22.);
const CROSS: RectF = rect(229., 12., 22., 21.);

pub(super) fn hit(x: f32, y: f32) -> Option<Action> {
    [
        (CROSS, Action::Close),
        (OPEN, Action::Open),
        (MUTE, Action::Dismiss),
    ]
    .into_iter()
    .find(|(r, _)| x >= r.X && x < r.X + r.Width && y >= r.Y && y < r.Y + r.Height)
    .map(|(_, action)| action)
}

// WattPulse canonical porcelain blue/white robot cat palette.
const INK: u32 = 0xff10152b;
const VISOR: u32 = 0xff1c203b;
const VISOR_SHEEN: u32 = 0xff2f3559;
const STEEL: u32 = 0xff7b99cc;
const ICE: u32 = 0xffbedaf8;
const PORCELAIN: u32 = 0xfff5f9ff;
const PURE_WHITE: u32 = 0xffffffff;
const SKY: u32 = 0xff69c6ff;
const BLUE: u32 = 0xff3b9eff;
const COBALT: u32 = 0xff2664b8;
const PINK: u32 = 0xffff8fb1;
const AMBER: u32 = 0xffff9e3d;
const GOLD: u32 = 0xffffda5c;
const AQUA: u32 = 0xff4cfae3;
const AQUA_GLINT: u32 = 0xffc6fff7;

// Draw equal-colour pixel runs in batches on exact unit grid coordinates.
unsafe fn stamp(g: *mut GpGraphics, x: f32, y: f32, unit: f32, rows: &[&str], accent: u32) {
    for (key, color) in [
        (b'K', INK),
        (b'V', VISOR),
        (b'D', VISOR_SHEEN),
        (b'S', STEEL),
        (b'L', ICE),
        (b'W', PORCELAIN),
        (b'F', PURE_WHITE),
        (b'C', SKY),
        (b'B', BLUE),
        (b'N', COBALT),
        (b'P', PINK),
        (b'O', AMBER),
        (b'Y', GOLD),
        (b'E', AQUA),
        (b'I', AQUA_GLINT),
        (b'A', accent),
    ] {
        let mut runs = [RectF::default(); 64];
        let mut count = 0;
        for (j, row) in rows.iter().enumerate() {
            let mut left = None;
            for (i, b) in row.bytes().chain([b'.']).enumerate() {
                if b == key {
                    left.get_or_insert(i);
                } else if let Some(start) = left.take() {
                    runs[count] = rect(
                        x + start as f32 * unit,
                        y + j as f32 * unit,
                        (i - start) as f32 * unit,
                        unit,
                    );
                    count += 1;
                    if count == runs.len() {
                        fill_rects(g, &runs, color);
                        count = 0;
                    }
                }
            }
        }
        fill_rects(g, &runs[..count], color);
    }
}

// Perky chunky robot-cat ears extend 2 rows into the head crown (zero gap on bounce).
const HEAD_EARS: &[&str] = &[
    "..KKKK..............KKKK..",
    ".KYYWWK............KWWYYK.",
    ".KOYPWWK..........KWWPYOK.",
    ".KOPPWWK..........KWWPPOK.",
    ".KLPPWWK..........KWWPPLK.",
    ".KLLWWWK..........KWWWLLK.",
];

// Broad boxy-rounded oversized robot-cat head (26 x 15 grid below ears = 104 x 76 DIP total).
const HEAD_SHELL: &[&str] = &[
    ".K.....KKKKKKKKKKKK.....K.",
    ".KLLWWWWFFFFFFFFFFWWWWLLK.",
    ".KLWWFFFWWWWWWWWWWFFFWWLK.",
    ".KCWWKKKKKKKKKKKKKKKKWWCK.",
    "KKCWKKDDDDDDDDDDDDDDKKWCKK",
    "KBCWKVVVVVVVVVVVVVVVVKWCBK",
    "KBCWKVVVVVVVVVVVVVVVVKWCBK",
    "KNCWKVVVVVVVVVVVVVVVVKWCNK",
    "KSLWKVVVVVVVVVVVVVVVVKWLSK",
    "KSLWKVVVVVVVVVVVVVVVVKWLSK",
    ".KLLKKVVVVVVVVVVVVVVKKLLK.",
    ".KLLWWKKKKKKKKKKKKKKWWLLK.",
    "..KLLWWWWWWWWWWWWWWWWLLK..",
    "...KSSLLLLLLLLLLLLLLSSK...",
    "....KKKKKKKKKKKKKKKKKK....",
];

// Compact upper HALF-BODY only (NO feet, NO legs — extends cleanly off the bottom edge).
// Narrow chibi torso (~61% head width) leaning slightly from the bottom-right corner.
const BODY_HALF: &[&str] = &[
    "..KBBBBAAABBBBK...",
    ".KBCBBYAAYBBCBK...",
    ".KLLWWFFFFWWLLK...",
    ".KLWWWFFFFWWWLK...",
    ".KLWWWWWWWWWWLK...",
    ".KLWWWWWWWWWWWLK..",
    ".KSLLWWWWWWWWLLK..",
    ".KSLLWWWWWWWWLLSK.",
    "..KSLWWWWWWWWLLSK.",
    "..KSSLLWWWWWWLLSK.",
    "..KSSLLWWWWWWLLSSK",
    "...KSLLWWWWWWLLSSK",
    "...KSSLLWWWWWLLSSK",
    "...KSSLLWWWWWLLSSK",
    "...KSSLLWWWWWLLSSK",
    "...KSSLLWWWWWLLSSK",
    "...KSSLLWWWWWLLSSK",
    "...KSSLLWWWWWLLSSK",
    "...KSSLLWWWWWLLSSK",
    "...KSSLLWWWWWLLSSK",
    "...KSSLLWWWWWLLSSK",
];

// Short, chubby chibi LEFT paw clutching the pixel-art handle right next to the chest (8 x 5).
// Moves smoothly 1:1 with the wavering sign so hand and sign waver together as one unit!
const PAW_LEFT_HOLD: &[&str] = &[
    ".KKKK...",
    "KFFWWKKK",
    "KWWCCWWK",
    "KLLBBLLK",
    ".KKKKKK.",
];

// Compact tucked left paw during Act 1 peek before grabbing the sign (5 x 4).
const PAW_LEFT_PEEK: &[&str] = &[
    ".KKK.",
    "KFFWK",
    "KCCBK",
    ".KKK.",
];

// Short stubby RIGHT shoulder cuff attached directly to the body (4 x 4).
const SHOULDER_RIGHT: &[&str] = &[
    "KKKK",
    "WWCK",
    "LLBK",
    "KKKK",
];

// Short, chubby RIGHT edge-clinging paw fused seamlessly with the right shoulder (7 x 7).
const PAW_RIGHT_EDGE: &[&str] = &[
    "..KKKKK",
    "KKWWWFF",
    "WWWWKKK",
    "LLWFFFW",
    ".KLLWWL",
    "..KLSKK",
    "...KKKK",
];

unsafe fn draw_cat_back(g: *mut GpGraphics, p: Pose, suit: u32) {
    let hx = p.head.0.round();
    let hy = p.head.1.round();
    let bx = (hx + 22. + p.body_shift.0).round();
    let by = (hy + 70. + p.body_shift.1).round();

    // Compact upper half-body emerging cleanly from the bottom-right corner (NO feet).
    stamp(g, bx, by, UNIT, BODY_HALF, suit);
    // Tiny stubby right shoulder bridge moving strictly with the body.
    stamp(g, bx + 58., by + 8., UNIT, SHOULDER_RIGHT, suit);
}

unsafe fn draw_cat_front(g: *mut GpGraphics, p: Pose, item: &Notice, suit: u32) {
    let hx = p.head.0.round();
    let hy = p.head.1.round();
    let bx = (hx + 22. + p.body_shift.0).round();
    let by = (hy + 70. + p.body_shift.1).round();
    let happy = item.alert.id == "test-alert" || item.alert.id.starts_with("vampire:");
    let urgent = item.critical();

    // Short right paw clutching right onto the bottom-right screen edge (anchored, never slides).
    if p.right_paw_y < HEIGHT + 16. {
        stamp(
            g,
            WIDTH - 7. * UNIT,
            (p.right_paw_y - 10.).round(),
            UNIT,
            PAW_RIGHT_EDGE,
            suit,
        );
    }

    // Short stubby left paw locked 1:1 to the handle grip point so the cat's hand visibly
    // wavers in smooth lockstep along with the angled pixel-art sign!
    if p.holding > 0.2 {
        let grip_pt = p.board_to_canvas(BOARD_GRIP.0, BOARD_GRIP.1);
        let px = lerp_f32(bx - 4., grip_pt.0 - 8., p.holding).clamp(bx - 28., bx - 2.);
        let py = lerp_f32(by + 12., grip_pt.1 - 10., p.holding).clamp(by - 2., by + 28.);
        // Rotate the clutching paw slightly with the sign's waver around its wrist so the
        // hand feels physically locked onto the angled handle!
        let hand_tilt = (p.tilt - TILT_REST) * 0.85 * p.holding;
        let mut st = 0;
        GdipSaveGraphics(g, &mut st);
        GdipTranslateWorldTransform(g, px.round() + 22., py.round() + 10., MatrixOrderPrepend);
        GdipRotateWorldTransform(g, hand_tilt, MatrixOrderPrepend);
        GdipTranslateWorldTransform(g, -22., -10., MatrixOrderPrepend);
        stamp(g, 0., 0., UNIT, PAW_LEFT_HOLD, suit);
        GdipRestoreGraphics(g, st);
    } else {
        stamp(g, bx - 4., by + 12., UNIT, PAW_LEFT_PEEK, suit);
    }

    // Perky ears (overlapping 2 rows behind crown -> zero seam on bounce) + oversized boxy head.
    let ear_y = (hy + p.ear_bounce).round();
    stamp(g, hx, ear_y, UNIT, HEAD_EARS, suit);
    stamp(g, hx, hy + 4. * UNIT, UNIT, HEAD_SHELL, suit);

    // Expressive LED eyes, cheek blushes & cat smile inside the curved dark-navy visor.
    let look_px = (p.look * 2.0).round();
    let visor_x = hx + 5. * UNIT + look_px;
    let visor_y = hy + 8. * UNIT;

    let draw_eye = |right_side: bool| {
        let ex = visor_x + if right_side { 11. * UNIT } else { 2. * UNIT };
        let ey = visor_y + 1. * UNIT;
        let rows: &[&str] = if p.blink {
            &["...", "EEE", "..."]
        } else if p.effort {
            if right_side {
                &[".EE", "EE.", ".EE"]
            } else {
                &["EE.", ".EE", "EE."]
            }
        } else if happy && p.wink && right_side {
            &[".EE", "EE.", ".EE"]
        } else if urgent {
            if right_side {
                &["OO.", "YFY", "YYY"]
            } else {
                &[".OO", "YFY", "YYY"]
            }
        } else {
            &["IEE", "EEE", "EEE"]
        };
        stamp(g, ex, ey, UNIT, rows, suit);
    };
    draw_eye(false);
    draw_eye(true);

    // Cute LED pink blushes tucked right under the outer eyes.
    let blush_y = visor_y + 5. * UNIT;
    stamp(g, visor_x + 1. * UNIT, blush_y, UNIT, &["PP"], suit);
    stamp(g, visor_x + 13. * UNIT, blush_y, UNIT, &["PP"], suit);

    // Expressive tiny LED cat mouth centered between the eyes.
    let mx = visor_x + 6. * UNIT;
    let my = visor_y + 3. * UNIT;
    let mouth: &[&str] = if p.blink {
        &["....", ".EE."]
    } else if p.effort {
        &[".EE.", ".EE."]
    } else if urgent {
        &[".YY.", "Y..Y"]
    } else if !happy {
        &[".EE.", ".EE."]
    } else {
        &["E..E", ".EE."]
    };
    stamp(g, mx, my, UNIT, mouth, suit);

    // Crisp pixel emotes floating cleanly in open air above the cat's ears.
    if p.spark != 0 {
        let rise = (p.spark as f32 - 1.0) * 4.0;
        let em_unit = if p.spark == 1 || p.spark == 4 { 2.0 } else { 3.0 };
        let mark: &[&str] = if urgent {
            &[
                ".KKK.", "KYYYK", "KYYYK", "KYYYK", ".KYK.", "..K..", ".KYK.", ".KKK.",
            ]
        } else if happy {
            &[
                ".KK.KK.", "KPPKPPK", "KPFPPPK", "KPPPPPK", ".KPPPK.", "..KPK..", "...K...",
            ]
        } else {
            &["...KK", "..KYK", ".KYYK", "KYYYYK", "..KYK", ".KYK", ".KK"]
        };
        stamp(g, hx + 82., (hy - 26. - rise).max(4.), em_unit, mark, suit);
        stamp(
            g,
            hx + 16.,
            (hy - 22. - rise).max(4.),
            em_unit,
            &["..Y..", ".YFY.", "YFWFY", ".YFY.", "..Y.."],
            suit,
        );
    }
}

// Helper: draw a true pixel-art stair-stepped rectangle snapped to the PX (3 DIP) grid.
unsafe fn fill_pixel_box(g: *mut GpGraphics, x: f32, y: f32, w: f32, h: f32, cut: f32, color: u32) {
    if cut <= 0. {
        fill_rects(g, &[rect(x, y, w, h)], color);
    } else {
        fill_rects(
            g,
            &[
                rect(x + cut, y, w - cut * 2., h),
                rect(x, y + cut, w, h - cut * 2.),
            ],
            color,
        );
    }
}

// Chunky hand-crafted pixel-art WattPulse signboard (strict PX = 3.0 DIP grid, bold INK
// stepped border, multi-tone pixel bevels, pixel rivets, tech grooves, ribbed grip handle
// and recessed pixel RPG card interior).
unsafe fn draw_pixel_placard(g: *mut GpGraphics, item: &Notice, light: bool) {
    let urgent = item.critical();
    let warn = !urgent && item.alert.id != "test-alert" && !item.alert.id.starts_with("vampire:");
    let (rim_main, rim_light, rim_glint, rim_shadow, paper, paper_shade, corner_pin) = if urgent {
        (
            0xffd94158,
            0xfffc8a9b,
            0xffffd6dc,
            0xff8a1d32,
            if light { 0xffffffff } else { 0xfffffaf7 },
            0xfff7dce1,
            0xffa52338,
        )
    } else if warn {
        (
            0xffe09626,
            0xffffd262,
            0xfffff1be,
            0xff91520a,
            if light { 0xffffffff } else { 0xfffffbf0 },
            0xfff5e5c4,
            0xffad620e,
        )
    } else {
        (
            0xff3f8ce4,
            0xff82ceff,
            0xffd9f2ff,
            0xff23529c,
            if light { 0xffffffff } else { 0xfff5faff },
            0xffd8e9fa,
            0xff2b64b8,
        )
    };

    // 1) Chunky pixel-stepped drop shadow behind the board & handle.
    let hx = BOARD_GRIP.0 - 3. * PX;
    fill_pixel_box(g, hx + PX, BOARD_H - PX, 6. * PX, 19. * PX, PX, with_alpha(0xff0b1326, 76));
    fill_pixel_box(g, 2. * PX, 2. * PX, BOARD_W, BOARD_H, 2. * PX, with_alpha(0xff0b1326, 72));

    // 2) Chunky pixel-art handheld handle with ribbed grip stripes & rounded pixel pommel.
    fill_pixel_box(g, hx, BOARD_H - 2. * PX, 6. * PX, 19. * PX, PX, INK);
    fill_rects(
        g,
        &[
            rect(hx + PX, BOARD_H - PX, 4. * PX, 16. * PX),
            rect(hx + 2. * PX, BOARD_H + 15. * PX, 2. * PX, PX),
        ],
        rim_main,
    );
    // Pixel highlight column & deep shadow column along the handle.
    fill_rects(g, &[rect(hx + PX, BOARD_H, PX, 14. * PX)], rim_light);
    fill_rects(g, &[rect(hx + 4. * PX, BOARD_H, PX, 14. * PX)], rim_shadow);
    // Two chunky pixel grip wrap bands + top collar shadow under the board.
    fill_rects(
        g,
        &[
            rect(hx + PX, BOARD_H, 4. * PX, PX),
            rect(hx + PX, BOARD_H + 4. * PX, 4. * PX, PX),
            rect(hx + PX, BOARD_H + 11. * PX, 4. * PX, PX),
        ],
        rim_shadow,
    );
    fill_rects(
        g,
        &[
            rect(hx + PX, BOARD_H + 5. * PX, 2. * PX, PX),
            rect(hx + PX, BOARD_H + 12. * PX, 2. * PX, PX),
        ],
        rim_glint,
    );

    // 3) Outer chunky pixel-art stepped frame (bold 3px INK outline matching the cat!).
    fill_pixel_box(g, 0., 0., BOARD_W, BOARD_H, 2. * PX, INK);
    // Bevel shadow base inside INK outline.
    fill_pixel_box(g, PX, PX, BOARD_W - 2. * PX, BOARD_H - 2. * PX, PX, rim_shadow);
    // Main frame body (leaves 3px deep pixel shade along bottom & right!).
    fill_pixel_box(g, PX, PX, BOARD_W - 3. * PX, BOARD_H - 3. * PX, PX, rim_main);
    // Crisp top & left pixel-art specular highlight edges.
    fill_rects(
        g,
        &[
            rect(3. * PX, PX, BOARD_W - 7. * PX, PX),
            rect(PX, 3. * PX, PX, BOARD_H - 7. * PX),
            // Pixel shine glint bursts on top-left & upper bevel!
            rect(5. * PX, PX, 10. * PX, PX),
            rect(18. * PX, PX, 3. * PX, PX),
            rect(BOARD_W - 14. * PX, PX, 6. * PX, PX),
        ],
        rim_light,
    );
    fill_rects(
        g,
        &[
            rect(6. * PX, PX, 6. * PX, PX),
            rect(18. * PX, PX, 2. * PX, PX),
            rect(BOARD_W - 12. * PX, PX, 3. * PX, PX),
        ],
        rim_glint,
    );
    // Pixel-art panel seam notches along top & bottom frame rims (tactile pixel-craft look!).
    for nx in [48., 132., 213.] {
        fill_rects(
            g,
            &[
                rect(nx, PX, PX, 2. * PX),
                rect(nx, BOARD_H - 3. * PX, PX, 2. * PX),
            ],
            rim_shadow,
        );
    }

    // 4) Recessed inner pixel-art card screen (dark inner rim + recessed top shadow + pixel paper).
    fill_pixel_box(g, 3. * PX, 3. * PX, BOARD_W - 6. * PX, BOARD_H - 6. * PX, PX, INK);
    fill_rects(
        g,
        &[rect(4. * PX, 4. * PX, BOARD_W - 8. * PX, BOARD_H - 8. * PX)],
        paper,
    );
    // Subtle 3px pixel inner top shadow & bottom sheen inside the card face.
    fill_rects(
        g,
        &[
            rect(4. * PX, 4. * PX, BOARD_W - 8. * PX, PX),
            rect(4. * PX, 4. * PX, PX, BOARD_H - 8. * PX),
        ],
        paper_shade,
    );
    // Crisp pixel corner pins inside the 4 corners of the card + outer corner rivets.
    for (cx, cy) in [
        (PX, PX),
        (BOARD_W - 3. * PX, PX),
        (PX, BOARD_H - 3. * PX),
        (BOARD_W - 3. * PX, BOARD_H - 3. * PX),
    ] {
        fill_rects(g, &[rect(cx, cy, 2. * PX, 2. * PX)], INK);
        fill_rects(g, &[rect(cx + 1., cy + 1., PX, PX)], rim_glint);
    }
    for (ix, iy) in [
        (5. * PX, 5. * PX),
        (BOARD_W - 6. * PX, 5. * PX),
        (5. * PX, BOARD_H - 6. * PX),
        (BOARD_W - 6. * PX, BOARD_H - 6. * PX),
    ] {
        fill_rects(g, &[rect(ix, iy, PX, PX)], with_alpha(corner_pin, 120));
    }
}

// Keep amounts and their units together. An unusually long unbreakable name
// goes to the native notification surface instead of losing its last words.
fn lines<'a>(text: &'a str, fits: impl Fn(&str) -> bool) -> Option<(&'a str, &'a str)> {
    if fits(text) {
        return Some((text, ""));
    }
    for sep in [" · ", " / ", " "] {
        for (at, _) in text.match_indices(sep) {
            let (head, tail) = text.split_at(at);
            let tail = if sep == " · " {
                &tail[sep.len()..]
            } else {
                tail.trim_start()
            };
            if !tail.starts_with('₫') && fits(head) && fits(tail) {
                return Some((head, tail));
            }
        }
    }
    None
}

unsafe fn lettering(
    g: *mut GpGraphics,
    item: &Notice,
    light: bool,
    mascot: HudMascot,
    hover: Option<Action>,
) -> bool {
    let mut family = null_mut();
    if GdipCreateFontFamilyFromName(w!("Segoe UI"), null_mut(), &mut family) != GdipOk {
        return false;
    }
    let make = |size, style| {
        let mut font = null_mut();
        GdipCreateFont(family, size, style, UnitPixel, &mut font);
        font
    };
    let caption = make(11.2, FontStyleBold.0);
    let action_font = make(11.8, FontStyleBold.0);
    let title_lg = make(14.2, FontStyleBold.0);
    let title_sm = make(13.0, FontStyleBold.0);
    let body_lg = make(12.8, FontStyleRegular.0);
    let body_sm = make(11.5, FontStyleRegular.0);
    let body_xs = make(10.6, FontStyleRegular.0);
    let fonts = [
        caption,
        action_font,
        title_lg,
        title_sm,
        body_lg,
        body_sm,
        body_xs,
    ];
    let mut valid = fonts.iter().all(|f| !f.is_null());
    if valid {
        let max_w = 230.;
        let message = &item.alert.body;
        let single_fits = text_width(g, message, body_lg) <= max_w;
        let (body_font, rows) = if single_fits {
            (body_lg, Some((message.as_str(), "")))
        } else if let Some(pair) = lines(message, |s| text_width(g, s, body_sm) <= max_w) {
            (body_sm, Some(pair))
        } else {
            (body_xs, lines(message, |s| text_width(g, s, body_xs) <= max_w))
        };
        let wrapped = rows.is_some_and(|(_, second)| !second.is_empty());
        let title_font = if wrapped || text_width(g, &item.alert.title, title_lg) > max_w {
            title_sm
        } else {
            title_lg
        };
        valid = rows.is_some() && text_width(g, &item.alert.title, title_font) <= max_w + 4.;

        let accent = if item.critical() {
            0xffb42338
        } else if item.alert.id != "test-alert" && !item.alert.id.starts_with("vampire:") {
            0xff9c5106
        } else {
            mascot.accent(true)
        };
        let ink = 0xff192038;
        let body_ink = 0xff3b445e;

        // Draw chunky pixel-art board with crisp nearest-pixel edges (`SmoothingModeNone`).
        GdipSetSmoothingMode(g, SmoothingModeNone);
        draw_pixel_placard(g, item, light);

        // Header: pixel activity glyph + WattPulse mode label + pixel-framed close button.
        let brand = format!("WattPulse · {}", get_mode_meta(&item.mode).name);
        draw_glyph(g, mascot.glyph(), 21., 18., 1.35, accent);
        draw_text(g, &brand, caption, accent, rect(38., 15., 186., 17.), false);

        // Pixel-styled close button box.
        let close_bg = if hover == Some(Action::Close) {
            if item.critical() { 0xfffad5dc } else { 0xffd7e9fc }
        } else {
            if item.critical() { 0xfffceef0 } else { 0xffedf4fc }
        };
        fill_pixel_box(g, CROSS.X, CROSS.Y + 2., CROSS.Width, CROSS.Height - 2., 2., 0xffb8c9e0);
        fill_rects(
            g,
            &[rect(CROSS.X + 2., CROSS.Y + 4., CROSS.Width - 4., CROSS.Height - 6.)],
            close_bg,
        );
        stamp(
            g,
            CROSS.X + 6.,
            CROSS.Y + 7.,
            1.7,
            &["A....A", ".A..A.", "..AA..", "..AA..", ".A..A.", "A....A"],
            0xff47556f,
        );

        // Alert title & 1- or 2-line body.
        draw_text_aligned(
            g,
            &item.alert.title,
            title_font,
            ink,
            rect(18., if wrapped { 31. } else { 33. }, 231., 20.),
            1,
            true,
        );
        if let Some((first, second)) = rows {
            if second.is_empty() {
                draw_text_aligned(g, first, body_font, body_ink, rect(18., 53., 231., 19.), 1, true);
            } else {
                draw_text_aligned(g, first, body_font, body_ink, rect(18., 49., 231., 15.), 1, true);
                draw_text_aligned(g, second, body_font, body_ink, rect(18., 63., 231., 15.), 1, true);
            }
        }

        // Pixel-dashed retro divider line above the action bar.
        let mut dashes = [RectF::default(); 38];
        let mut dn = 0;
        let mut dx = 21.;
        while dx < BOARD_W - 24. && dn < dashes.len() {
            dashes[dn] = rect(dx, 76., PX, 2.);
            dn += 1;
            dx += 2. * PX;
        }
        fill_rects(g, &dashes[..dn], 0xffbfd0e6);

        // Pixel-framed interactive buttons (crisp pixel borders + tactile hover fill).
        for (r, action, label, color) in [
            (OPEN, Action::Open, "Mở WattPulse", accent),
            (MUTE, Action::Dismiss, "Tắt lời nhắc", 0xff3b4761),
        ] {
            let is_hover = hover == Some(action);
            let border = if is_hover {
                color
            } else if action == Action::Open {
                with_alpha(accent, 145)
            } else {
                0xffb8c9e0
            };
            let fill = if is_hover {
                if item.critical() { 0xfffad8de } else { 0xffdcedff }
            } else if action == Action::Open {
                if item.critical() { 0xfffef0f2 } else { 0xffebf4ff }
            } else {
                0xfff4f7fc
            };
            fill_pixel_box(g, r.X, r.Y, r.Width, r.Height, 2., border);
            fill_rects(g, &[rect(r.X + 2., r.Y + 2., r.Width - 4., r.Height - 4.)], fill);
            fill_rects(g, &[rect(r.X + 4., r.Y + 2., r.Width - 8., 2.)], PURE_WHITE);
            draw_text_aligned(g, label, action_font, color, r, 1, true);
        }
    }
    for font in fonts {
        if !font.is_null() {
            GdipDeleteFont(font);
        }
    }
    GdipDeleteFontFamily(family);
    valid
}

unsafe fn graphics(surface: &Surface, scale: f32) -> Option<*mut GpGraphics> {
    let mut g = null_mut();
    if GdipCreateFromHDC(surface.dc, &mut g) != GdipOk || g.is_null() {
        return None;
    }
    GdipSetSmoothingMode(g, SmoothingModeNone);
    GdipSetTextRenderingHint(g, TextRenderingHintAntiAliasGridFit);
    GdipScaleWorldTransform(g, scale, scale, MatrixOrderPrepend);
    Some(g)
}

pub(super) unsafe fn paint(
    surface: &Surface,
    scale: f32,
    item: &Notice,
    light: bool,
    hover: Option<Action>,
    p: Pose,
) -> bool {
    let Some(g) = graphics(surface, scale) else {
        return false;
    };
    GdipGraphicsClear(g, 0);
    let mascot = HudMascot::for_scene(HudSceneKind::Standard, &item.mode, "");
    let suit = mascot.accent(false);

    // Layer 1: Upper half-body anchored in the bottom-right corner (NO feet).
    draw_cat_back(g, p, suit);

    // Layer 2: Compact diagonally angled chunky pixel-art notice signboard extending left.
    if p.board_alpha > 0.02 {
        let mut state = 0;
        GdipSaveGraphics(g, &mut state);
        GdipTranslateWorldTransform(g, p.board_anchor.0, p.board_anchor.1, MatrixOrderPrepend);
        GdipRotateWorldTransform(g, p.tilt, MatrixOrderPrepend);
        GdipScaleWorldTransform(g, p.board_scale, p.board_scale, MatrixOrderPrepend);
        GdipTranslateWorldTransform(g, -BOARD_GRIP.0, -BOARD_GRIP.1, MatrixOrderPrepend);
        GdipSetSmoothingMode(g, SmoothingModeNone);
        GdipSetTextRenderingHint(g, TextRenderingHintAntiAlias);
        let ok = lettering(g, item, light, mascot, hover);
        if p.board_alpha < 0.99 {
            let cover = (1. - p.board_alpha).clamp(0., 1.);
            fill_rects(
                g,
                &[rect(12., 12., BOARD_W - 24., BOARD_H - 24.)],
                with_alpha(0xfff5faff, (cover * 230.) as u8),
            );
        }
        GdipRestoreGraphics(g, state);
        if !ok {
            GdipDeleteGraphics(g);
            return false;
        }
    }

    // Layer 3: Short stubby cat paws (left paw wavering along with the sign), head & emotes.
    GdipSetSmoothingMode(g, SmoothingModeNone);
    draw_cat_front(g, p, item, suit);

    GdipDeleteGraphics(g);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sprite_grids_have_uniform_row_widths() {
        for (name, rows, expected) in [
            ("HEAD_EARS", HEAD_EARS, 26),
            ("HEAD_SHELL", HEAD_SHELL, 26),
            ("BODY_HALF", BODY_HALF, 18),
            ("PAW_LEFT_HOLD", PAW_LEFT_HOLD, 8),
            ("PAW_LEFT_PEEK", PAW_LEFT_PEEK, 5),
            ("SHOULDER_RIGHT", SHOULDER_RIGHT, 4),
            ("PAW_RIGHT_EDGE", PAW_RIGHT_EDGE, 7),
        ] {
            for (idx, row) in rows.iter().enumerate() {
                assert_eq!(row.len(), expected, "{name} row {idx} width mismatch");
            }
        }
    }

    #[test]
    fn corner_half_body_peek_diagonal_hoist_and_coupled_hand_waver() {
        let pose = |ms| Pose::at(ms, 7320, true, false).unwrap();
        let peek = pose(225);
        let squat = pose(465);
        let overshoot = pose(810);
        let rest = pose(ENTER);

        // Edge paw catches cleanly with the peek before board appears, then squats in anticipation.
        assert_eq!(peek.right_paw_y, RIGHT_PAW_Y);
        assert!(peek.head.1 < HEIGHT - 90.);
        assert_eq!(peek.board_alpha, 0.);
        assert!(squat.head.1 > peek.head.1 + 10.);
        assert!(squat.effort);

        // Cat sits tightly at the bottom-right screen corner (within ~18 DIP of right edge).
        assert!(WIDTH - (rest.head.0 + 26. * UNIT) <= 18.);

        // Hoist swings angled board up-left with slight overshoot and settles into diagonal lean.
        assert!(overshoot.board_anchor.1 < rest.board_anchor.1);
        assert!(overshoot.board_scale > 1.0);
        assert!(rest.tilt < -9.5 && rest.tilt > -14.0);
        assert!(rest.ready);

        // Half-body stays rooted past the bottom edge even at peak bounce (no feet floating).
        assert!(overshoot.head.1 + 70. + overshoot.body_shift.1 + 21. * UNIT > HEIGHT);

        // Board extends diagonally left while cat sits in foreground at bottom-right.
        let (tl_x, tl_y) = rest.board_to_canvas(0., 0.);
        let (tr_x, tr_y) = rest.board_to_canvas(BOARD_W, 0.);
        let (_, bl_y) = rest.board_to_canvas(0., BOARD_H);
        assert!(tl_x > 8. && tr_x < rest.head.0 + 10.);
        assert!(tr_y > 20. && tl_y > tr_y + 30. && bl_y < HEIGHT - 6.);

        // Coupled waver: sign AND grip anchor visibly sway together while right paw stays locked.
        let (a, b) = (pose(ENTER + 650), pose(ENTER + 1950));
        assert_eq!((a.right_paw_y, b.right_paw_y), (RIGHT_PAW_Y, RIGHT_PAW_Y));
        assert!(a.tilt > rest.tilt + 2.0 && b.tilt < rest.tilt - 2.0);
        assert!(a.board_anchor.1 < rest.board_anchor.1 - 2.5);
        assert!(b.board_anchor.1 > rest.board_anchor.1 + 2.5);
        for p in [rest, a, b] {
            for action in [Action::Close, Action::Open, Action::Dismiss] {
                let (cx, cy) = p.action_center(action);
                assert_eq!(p.hit(cx, cy), Some(action));
            }
        }
    }

    #[test]
    fn urgent_text_and_actions_are_available_before_the_cat_finishes_popping_up() {
        let first = Pose::at(0, 6000, true, true).unwrap();
        let peak = Pose::at(165, 6000, true, true).unwrap();
        assert_ne!(first.head, peak.head);
        assert!(peak.spark > 0);
        for p in [first, peak] {
            assert!(p.ready);
            assert_eq!((p.board_scale, p.alpha, p.tilt), (1., 1., TILT_REST));
            let (cx, cy) = p.action_center(Action::Close);
            assert_eq!(p.hit(cx, cy), Some(Action::Close));
        }
    }

    #[test]
    fn two_line_copy_keeps_units_and_vietnamese_accents() {
        assert_eq!(
            lines(
                "Tháng này · 1.234.567.890 ₫ / 1.200.000.000 ₫",
                |s| s.chars().count() <= 35
            ),
            Some(("Tháng này", "1.234.567.890 ₫ / 1.200.000.000 ₫"))
        );
        assert_eq!(
            lines("Giới hạn giờ dùng máy", |_| true),
            Some(("Giới hạn giờ dùng máy", ""))
        );
        assert!(lines("rấtdài", |_| false).is_none());
    }
}
