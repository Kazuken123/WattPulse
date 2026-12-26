use std::sync::OnceLock;
use std::time::Instant;

const FRAME_WIDTH: usize = 28;
const FRAME_HEIGHT: usize = 16;
const FRAMES: usize = 12;
const ROWS: usize = 8;
const ATLAS_WIDTH: usize = FRAME_WIDTH * FRAMES;
const ATLAS_HEIGHT: usize = FRAME_HEIGHT * ROWS;

pub(super) const X: f32 = 22.0;
pub(super) const RIGHT: f32 = X + 2.0 * FRAME_WIDTH as f32;

fn atlas() -> Option<&'static [u8]> {
    static ATLAS: OnceLock<Option<Vec<u8>>> = OnceLock::new();
    ATLAS
        .get_or_init(|| {
            let bytes = include_bytes!("../../../../src/assets/hud-mascot.png");
            let mut reader = png::Decoder::new(&bytes[..]).read_info().ok()?;
            let mut pixels = vec![0; reader.output_buffer_size()];
            let info = reader.next_frame(&mut pixels).ok()?;
            if info.width as usize != ATLAS_WIDTH
                || info.height as usize != ATLAS_HEIGHT
                || info.color_type != png::ColorType::Rgba
                || info.bit_depth != png::BitDepth::Eight
            {
                return None;
            }
            // The layered window uses premultiplied BGRA. Opaque sprite pixels can
            // be copied directly, while transparent ones reveal the saved backdrop.
            for pixel in pixels.chunks_exact_mut(4) {
                if !matches!(pixel[3], 0 | 255) {
                    return None;
                }
                pixel.swap(0, 2);
            }
            Some(pixels)
        })
        .as_deref()
}

pub(super) struct Clock {
    row: usize,
    started: Instant,
    frame_ms: u64,
}

impl Clock {
    pub(super) fn new(now: Instant) -> Self {
        Self {
            row: 0,
            started: now,
            frame_ms: 0,
        }
    }

    pub(super) fn set(&mut self, row: usize, frame_ms: u64, now: Instant) -> bool {
        if self.row == row && self.frame_ms == frame_ms {
            return false;
        }
        self.row = row;
        self.frame_ms = frame_ms;
        self.started = now;
        true
    }

    pub(super) fn frame(&self, now: Instant) -> usize {
        if self.frame_ms == 0 {
            return 0;
        }
        let elapsed = now.saturating_duration_since(self.started).as_millis() as u64;
        (elapsed / self.frame_ms % FRAMES as u64) as usize
    }
}

#[derive(Default)]
pub(super) struct Sprite {
    offset: usize,
    width: usize,
    height: usize,
    stride: usize,
    background: Vec<u8>,
}

impl Sprite {
    pub(super) fn capture(&mut self, pixels: &[u8], width: usize, scale: f32, y: f32) {
        let x = (X * scale).round() as usize;
        let y = (y * scale).round() as usize;
        self.width = (2.0 * FRAME_WIDTH as f32 * scale).round() as usize;
        self.height = (2.0 * FRAME_HEIGHT as f32 * scale).round() as usize;
        self.stride = width * 4;
        self.offset = y * self.stride + x * 4;
        self.background.clear();
        if x + self.width > width || (y + self.height) * self.stride > pixels.len() {
            return;
        }
        for line in 0..self.height {
            let start = self.offset + line * self.stride;
            self.background
                .extend_from_slice(&pixels[start..start + self.width * 4]);
        }
    }

    pub(super) fn draw(&self, pixels: &mut [u8], clock: &Clock, now: Instant) {
        let Some(atlas) = atlas() else { return };
        if clock.row >= ROWS || self.background.is_empty() {
            return;
        }
        let frame_x = clock.frame(now) * FRAME_WIDTH;
        for (y, background) in self.background.chunks_exact(self.width * 4).enumerate() {
            let start = self.offset + y * self.stride;
            let line = &mut pixels[start..start + self.width * 4];
            line.copy_from_slice(background);
            let source_y = clock.row * FRAME_HEIGHT + y * FRAME_HEIGHT / self.height;
            for (x, pixel) in line.chunks_exact_mut(4).enumerate() {
                let source_x = frame_x + x * FRAME_WIDTH / self.width;
                let offset = (source_y * ATLAS_WIDTH + source_x) * 4;
                if atlas[offset + 3] == 255 {
                    pixel.copy_from_slice(&atlas[offset..offset + 4]);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn clock_keeps_phase_on_telemetry_updates_and_stops_for_reduced_motion() {
        let now = Instant::now();
        let mut clock = Clock::new(now);
        clock.set(1, 125, now);
        let later = now + Duration::from_millis(1375);
        assert!(!clock.set(1, 125, later));
        assert_eq!(clock.frame(later), 11);
        assert_eq!(clock.frame(later + Duration::from_millis(125)), 0);
        assert!(clock.set(4, 125, later));
        assert_eq!(clock.frame(later), 0);
        assert!(clock.set(4, 0, later));
        assert_eq!(clock.frame(later + Duration::from_secs(5)), 0);
    }

    #[test]
    fn sprite_restores_transparency_and_keeps_pixels_sharp_at_fractional_dpi() {
        let atlas = atlas().expect("valid RGBA atlas");
        let now = Instant::now();
        let mut clock = Clock::new(now);
        let mut sprite = Sprite::default();
        let width = 120;
        let mut pixels = vec![18; width * 64 * 4];
        sprite.capture(&pixels, width, 1.25, 8.0);
        assert_eq!((sprite.width, sprite.height), (70, 40));
        for row in 0..ROWS {
            clock.set(row, 125, now);
            for frame in 0..FRAMES {
                sprite.draw(
                    &mut pixels,
                    &clock,
                    now + Duration::from_millis(frame as u64 * 125),
                );
                for y in 0..sprite.height {
                    for x in 0..sprite.width {
                        let source = ((row * FRAME_HEIGHT + y * 2 / 5) * ATLAS_WIDTH
                            + frame * FRAME_WIDTH
                            + x * 2 / 5)
                            * 4;
                        let dest = sprite.offset + y * sprite.stride + x * 4;
                        let expected = if atlas[source + 3] == 0 {
                            &[18; 4]
                        } else {
                            &atlas[source..source + 4]
                        };
                        assert_eq!(&pixels[dest..dest + 4], expected);
                    }
                }
            }
        }
        assert!(pixels[..sprite.offset].iter().all(|&byte| byte == 18));
    }
}
