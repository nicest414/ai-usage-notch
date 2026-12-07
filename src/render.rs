use crate::model::{AiService, AiUsage, DockSide, remaining_color};
use fontdue::{Font, FontSettings};
use std::path::PathBuf;
use tiny_skia::*;

pub const WIDTH: f32 = 360.0;
pub fn height(n: usize) -> f32 {
    (80.0 + n as f32 * 80.0).max(208.0)
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Ring(usize),
    Refresh,
    Side,
    Monitor,
    Pin,
    Quit,
    Card,
    Adjust,
}
#[derive(Clone, Copy)]
pub struct HitBox {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub action: Action,
}
impl HitBox {
    pub fn contains(self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
}
pub struct Frame {
    pub pixmap: Pixmap,
    pub hits: Vec<HitBox>,
}
pub struct Renderer {
    regular: Font,
    bold: Font,
}
const WHITE: [u8; 3] = [234, 237, 243];
const MUTED: [u8; 3] = [143, 150, 164];
const TRACK: [u8; 3] = [47, 52, 62];
fn paint(c: [u8; 3]) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color_rgba8(c[0], c[1], c[2], 255);
    p
}
struct Canvas {
    pix: Pixmap,
    scale: f32,
}
impl Canvas {
    fn transform(&self) -> Transform {
        Transform::from_scale(self.scale, self.scale)
    }
    fn fill(&mut self, path: Path, c: [u8; 3]) {
        self.pix
            .fill_path(&path, &paint(c), FillRule::Winding, self.transform(), None);
    }
    fn stroke(&mut self, path: Path, c: [u8; 3], width: f32) {
        self.pix.stroke_path(
            &path,
            &paint(c),
            &Stroke {
                width,
                line_cap: LineCap::Round,
                line_join: LineJoin::Round,
                ..Stroke::default()
            },
            self.transform(),
            None,
        );
    }
    fn line(&mut self, points: &[(f32, f32)], c: [u8; 3], width: f32) {
        let mut b = PathBuilder::new();
        b.move_to(points[0].0, points[0].1);
        for &(x, y) in &points[1..] {
            b.line_to(x, y);
        }
        if let Some(p) = b.finish() {
            self.stroke(p, c, width)
        }
    }
    fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, c: [u8; 3]) {
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        let r = r.min(w / 2.0).min(h / 2.0);
        let mut b = PathBuilder::new();
        b.move_to(x + r, y);
        b.line_to(x + w - r, y);
        b.quad_to(x + w, y, x + w, y + r);
        b.line_to(x + w, y + h - r);
        b.quad_to(x + w, y + h, x + w - r, y + h);
        b.line_to(x + r, y + h);
        b.quad_to(x, y + h, x, y + h - r);
        b.line_to(x, y + r);
        b.quad_to(x, y, x + r, y);
        b.close();
        self.fill(b.finish().unwrap(), c);
    }
    fn arc(&mut self, x: f32, y: f32, r: f32, start: f32, sweep: f32, c: [u8; 3], width: f32) {
        if sweep.abs() < 0.01 {
            return;
        }
        let steps = (sweep.abs() / 3.0).ceil() as usize;
        let points: Vec<_> = (0..=steps)
            .map(|i| {
                let a = (start + sweep * i as f32 / steps as f32).to_radians();
                (x + r * a.cos(), y + r * a.sin())
            })
            .collect();
        self.line(&points, c, width);
    }
    fn text(&mut self, font: &Font, text: &str, x: f32, baseline: f32, size: f32, c: [u8; 3]) {
        let mut pen = x * self.scale;
        for ch in text.chars() {
            let (m, bitmap) = font.rasterize(ch, size * self.scale);
            if m.width > 0 && m.height > 0 {
                let mut glyph = Pixmap::new(m.width as u32, m.height as u32).unwrap();
                for (dst, alpha) in glyph.data_mut().chunks_exact_mut(4).zip(bitmap) {
                    for j in 0..3 {
                        dst[j] = ((c[j] as u16 * alpha as u16 + 127) / 255) as u8;
                    }
                    dst[3] = alpha;
                }
                self.pix.draw_pixmap(
                    (pen + m.xmin as f32).round() as i32,
                    (baseline * self.scale - m.height as f32 - m.ymin as f32).round() as i32,
                    glyph.as_ref(),
                    &PixmapPaint::default(),
                    Transform::identity(),
                    None,
                );
            }
            pen += m.advance_width;
        }
    }
    fn icon(&mut self, service: AiService, x: f32, y: f32, r: f32) {
        match service {
            AiService::Gemini => {
                let mut b = PathBuilder::new();
                b.move_to(x, y - r);
                b.quad_to(x + 2.0, y - 2.0, x + r, y);
                b.quad_to(x + 2.0, y + 2.0, x, y + r);
                b.quad_to(x - 2.0, y + 2.0, x - r, y);
                b.quad_to(x - 2.0, y - 2.0, x, y - r);
                b.close();
                let mut p = paint([125, 164, 255]);
                p.shader = LinearGradient::new(
                    Point::from_xy(x - r, y - r),
                    Point::from_xy(x + r, y + r),
                    vec![
                        GradientStop::new(0.0, Color::from_rgba8(88, 179, 255, 255)),
                        GradientStop::new(1.0, Color::from_rgba8(206, 121, 245, 255)),
                    ],
                    SpreadMode::Pad,
                    Transform::identity(),
                )
                .unwrap();
                self.pix.fill_path(
                    &b.finish().unwrap(),
                    &p,
                    FillRule::Winding,
                    self.transform(),
                    None,
                );
            }
            AiService::Codex => {
                for i in 0..6 {
                    let a = (i as f32 * 60.0).to_radians();
                    let point = |radius: f32, angle: f32| {
                        (x + radius * angle.cos(), y + radius * angle.sin())
                    };
                    self.line(
                        &[
                            point(r, a),
                            point(r, a + 1.0472),
                            point(r * 0.48, a + 1.0472),
                            point(r * 0.48, a + 0.1),
                        ],
                        WHITE,
                        1.6,
                    );
                }
            }
            AiService::Claude => {
                for i in 0..6 {
                    let a = (i as f32 * 30.0).to_radians();
                    self.line(
                        &[
                            (x - r * a.cos(), y - r * a.sin()),
                            (x + r * a.cos(), y + r * a.sin()),
                        ],
                        [221, 155, 123],
                        1.9,
                    );
                }
            }
        }
    }
}
impl Renderer {
    pub fn new() -> Result<Self, String> {
        #[cfg(windows)]
        let (regular, bold) = {
            let root = std::env::var_os("WINDIR")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("C:/Windows"))
                .join("Fonts");
            (
                vec![root.join("segoeui.ttf"), root.join("arial.ttf")],
                vec![root.join("segoeuib.ttf"), root.join("arialbd.ttf")],
            )
        };
        #[cfg(target_os = "macos")]
        let (regular, bold) = {
            let paths: Vec<PathBuf> = [
                "/System/Library/Fonts/SFNS.ttf",
                "/System/Library/Fonts/HelveticaNeue.ttc",
                "/System/Library/Fonts/Helvetica.ttc",
                "/Library/Fonts/Arial.ttf",
                "/System/Library/Fonts/Supplemental/Arial.ttf",
            ]
            .into_iter()
            .map(PathBuf::from)
            .collect();
            let mut bold = vec![PathBuf::from(
                "/System/Library/Fonts/Supplemental/Arial Bold.ttf",
            )];
            bold.extend(paths.clone());
            (paths, bold)
        };
        #[cfg(target_os = "linux")]
        let (regular, bold) = (
            [
                "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
                "/usr/share/fonts/TTF/DejaVuSans.ttf",
                "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
                "/usr/share/fonts/truetype/liberation2/LiberationSans-Regular.ttf",
                "/usr/share/fonts/noto/NotoSans-Regular.ttf",
            ]
            .into_iter()
            .map(PathBuf::from)
            .collect::<Vec<_>>(),
            [
                "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
                "/usr/share/fonts/TTF/DejaVuSans-Bold.ttf",
                "/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf",
            ]
            .into_iter()
            .map(PathBuf::from)
            .collect::<Vec<_>>(),
        );
        let load = |paths: &[PathBuf]| {
            paths.iter().find_map(|path| {
                std::fs::read(path)
                    .ok()
                    .and_then(|bytes| Font::from_bytes(bytes, FontSettings::default()).ok())
            })
        };
        let regular_font = load(&regular).ok_or(
            "No supported system font found; install DejaVu Sans, Arial, or a system font",
        )?;
        let bold_font = load(&bold)
            .or_else(|| load(&regular))
            .ok_or("No supported bold font found")?;
        Ok(Self {
            regular: regular_font,
            bold: bold_font,
        })
    }
    pub fn render(
        &self,
        usage: &[AiUsage],
        side: DockSide,
        selected: Option<usize>,
        pinned: bool,
        scale: f32,
        adjusting: bool,
        notch_shift_y: f32,
    ) -> Frame {
        let scale = if scale.is_finite() {
            scale.clamp(0.5, 8.0)
        } else {
            1.0
        };
        let h = height(usage.len());
        let mut c = Canvas {
            pix: Pixmap::new((WIDTH * scale).round() as u32, (h * scale).round() as u32).unwrap(),
            scale,
        };
        let mut hits = Vec::new();
        // Draw one path and reflect only its geometry; text/icons remain upright.
        let inset = (h - (48.0 + usage.len() as f32 * 80.0)) / 2.0;
        let notch_top = inset + notch_shift_y;
        let mut b = PathBuilder::new();
        let bottom = h - inset + notch_shift_y;
        b.move_to(360.0, notch_top - 16.0);
        b.quad_to(360.0, notch_top, 344.0, notch_top);
        b.line_to(314.0, notch_top);
        b.quad_to(296.0, notch_top, 296.0, notch_top + 18.0);
        b.line_to(296.0, bottom - 18.0);
        b.quad_to(296.0, bottom, 314.0, bottom);
        b.line_to(344.0, bottom);
        b.quad_to(360.0, bottom, 360.0, bottom + 16.0);
        b.close();
        let mut path = b.finish().unwrap();
        if side == DockSide::Left {
            path = path
                .transform(Transform::from_row(-1.0, 0.0, 0.0, 1.0, 360.0, 0.0))
                .unwrap();
        }
        c.fill(path.clone(), [10, 11, 14]);
        if adjusting {
            let mut highlight = paint([56, 189, 248]);
            highlight.set_color_rgba8(56, 189, 248, 217);
            c.pix.stroke_path(
                &path,
                &highlight,
                &Stroke {
                    width: 1.6,
                    ..Stroke::default()
                },
                c.transform(),
                None,
            );
        } else {
            c.stroke(path, [33, 36, 43], 0.7);
        }
        let cx = if side == DockSide::Right { 328.0 } else { 32.0 };
        if adjusting {
            for (y, direction) in [
                ((notch_top + 5.0).max(8.0), 1.0),
                ((bottom - 5.0).min(h - 8.0), -1.0),
            ] {
                let mut handle = PathBuilder::new();
                handle.move_to(cx, y);
                handle.line_to(cx - 4.0, y + direction * 5.0);
                handle.line_to(cx + 4.0, y + direction * 5.0);
                handle.close();
                c.fill(handle.finish().unwrap(), [56, 189, 248]);
            }
        }
        for (i, u) in usage.iter().enumerate() {
            let cy = notch_top + 38.0 + i as f32 * 80.0;
            c.arc(cx, cy, 22.0, -140.0, 100.0, TRACK, 3.8);
            c.arc(cx, cy, 22.0, 170.0, -160.0, TRACK, 3.8);
            // Screen coordinates grow downward, so 170 -> 10 decreasing crosses the bottom.
            if u.has_data {
                c.arc(
                    cx,
                    cy,
                    22.0,
                    -140.0,
                    u.current.percent as f32,
                    remaining_color(u.current.percent),
                    3.8,
                );
                c.arc(
                    cx,
                    cy,
                    22.0,
                    170.0,
                    -160.0 * u.secondary.percent as f32 / 100.0,
                    remaining_color(u.secondary.percent),
                    3.8,
                );
            }
            c.icon(u.service, cx, cy, 10.0);
            let label = if u.has_data {
                format!("{}%", u.current.percent)
            } else {
                "--".into()
            };
            let label_width: f32 = label
                .chars()
                .map(|ch| self.bold.metrics(ch, 12.0).advance_width)
                .sum();
            c.text(
                &self.bold,
                &label,
                cx - label_width / 2.0,
                cy + 43.0,
                12.0,
                [255, 255, 255],
            );
            hits.push(HitBox {
                x: cx - 28.0,
                y: cy - 27.0,
                w: 56.0,
                h: 76.0,
                action: Action::Ring(i),
            });
        }
        if let Some(index) = selected.filter(|i| !adjusting && *i < usage.len()) {
            let u = &usage[index];
            let cy = notch_top + 38.0 + index as f32 * 80.0;
            let x = if side == DockSide::Right { 8.0 } else { 80.0 };
            let card_h = 184.0;
            let y = (cy - 58.0).clamp(8.0, (h - card_h - 8.0).max(8.0));
            let tip_y = cy.clamp(y + 18.0, y + card_h - 18.0);
            c.rect(x - 1.0, y - 1.0, 273.0, 186.0, 15.0, [49, 54, 65]);
            c.rect(x, y, 271.0, 184.0, 14.0, [19, 22, 29]);
            let edge = if side == DockSide::Right {
                x + 271.0
            } else {
                x
            };
            let tip = if side == DockSide::Right { 297.0 } else { 63.0 };
            let mut b = PathBuilder::new();
            b.move_to(edge, tip_y - 9.0);
            b.line_to(tip, tip_y);
            b.line_to(edge, tip_y + 9.0);
            b.close();
            c.fill(b.finish().unwrap(), [19, 22, 29]);
            hits.push(HitBox {
                x,
                y,
                w: 271.0,
                h: 184.0,
                action: Action::Card,
            });
            hits.push(HitBox {
                x: edge.min(tip),
                y: tip_y - 9.0,
                w: (edge - tip).abs(),
                h: 18.0,
                action: Action::Card,
            });
            c.icon(u.service, x + 19.0, y + 24.0, 7.5);
            c.text(
                &self.bold,
                &format!("{} Usage", u.name),
                x + 33.0,
                y + 28.0,
                12.0,
                WHITE,
            );
            for (j, action) in [
                Action::Refresh,
                Action::Side,
                Action::Monitor,
                Action::Pin,
                Action::Quit,
            ]
            .into_iter()
            .enumerate()
            {
                let bx = x + 151.0 + j as f32 * 23.0;
                let by = y + 15.0;
                let color = if action == Action::Pin && pinned {
                    [28, 215, 96]
                } else {
                    MUTED
                };
                match action {
                    Action::Refresh => {
                        c.arc(bx + 8.0, by + 8.0, 5.0, 40.0, 290.0, color, 1.2);
                        c.line(
                            &[
                                (bx + 10.0, by + 2.0),
                                (bx + 13.0, by + 4.0),
                                (bx + 13.0, by),
                            ],
                            color,
                            1.2,
                        );
                    }
                    Action::Side => {
                        c.line(
                            &[
                                (bx + 2.0, by + 5.0),
                                (bx + 14.0, by + 5.0),
                                (bx + 11.0, by + 2.0),
                            ],
                            color,
                            1.2,
                        );
                        c.line(
                            &[
                                (bx + 14.0, by + 11.0),
                                (bx + 2.0, by + 11.0),
                                (bx + 5.0, by + 14.0),
                            ],
                            color,
                            1.2,
                        );
                    }
                    Action::Monitor => {
                        c.rect(bx + 1.0, by + 2.0, 14.0, 10.0, 1.0, color);
                        c.rect(bx + 2.0, by + 3.0, 12.0, 8.0, 0.5, [19, 22, 29]);
                        c.line(
                            &[
                                (bx + 8.0, by + 12.0),
                                (bx + 8.0, by + 15.0),
                                (bx + 4.0, by + 15.0),
                                (bx + 12.0, by + 15.0),
                            ],
                            color,
                            1.0,
                        );
                    }
                    Action::Pin => {
                        c.line(
                            &[
                                (bx + 4.0, by + 2.0),
                                (bx + 12.0, by + 2.0),
                                (bx + 11.0, by + 8.0),
                                (bx + 14.0, by + 10.0),
                                (bx + 2.0, by + 10.0),
                                (bx + 5.0, by + 8.0),
                                (bx + 4.0, by + 2.0),
                            ],
                            color,
                            1.0,
                        );
                        c.line(&[(bx + 8.0, by + 10.0), (bx + 8.0, by + 16.0)], color, 1.0);
                    }
                    Action::Quit => {
                        c.line(&[(bx + 4.0, by + 4.0), (bx + 12.0, by + 12.0)], color, 1.3);
                        c.line(&[(bx + 12.0, by + 4.0), (bx + 4.0, by + 12.0)], color, 1.3);
                    }
                    _ => {}
                }
                hits.push(HitBox {
                    x: bx - 2.0,
                    y: by - 4.0,
                    w: 22.0,
                    h: 25.0,
                    action,
                });
            }
            c.rect(x + 14.0, y + 46.0, 243.0, 1.0, 0.0, [40, 45, 55]);
            for (j, limit) in [&u.current, &u.secondary].iter().enumerate() {
                let by = y + 67.0 + j as f32 * 61.0;
                c.text(&self.regular, &limit.label, x + 15.0, by, 11.0, WHITE);
                let reset_size = 9.0;
                let width: f32 = limit
                    .reset
                    .chars()
                    .map(|ch| self.regular.metrics(ch, reset_size).advance_width)
                    .sum();
                c.text(
                    &self.regular,
                    &limit.reset,
                    x + 256.0 - width,
                    by,
                    reset_size,
                    MUTED,
                );
                c.rect(x + 15.0, by + 10.0, 241.0, 5.0, 2.5, TRACK);
                if u.has_data {
                    c.rect(
                        x + 15.0,
                        by + 10.0,
                        241.0 * limit.percent as f32 / 100.0,
                        5.0,
                        2.5,
                        remaining_color(limit.percent),
                    );
                }
                c.text(
                    &self.regular,
                    &limit.detail_text,
                    x + 15.0,
                    by + 33.0,
                    11.0,
                    if u.has_data {
                        remaining_color(limit.percent)
                    } else {
                        MUTED
                    },
                );
            }
        }
        Frame {
            pixmap: c.pix,
            hits,
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::visible_usages;

    #[test]
    fn bottom_docked_card_and_last_detail_are_fully_visible() {
        let r = Renderer::new().expect("system font");
        for n in [1, 2, 3] {
            let mut codex = AiUsage::unavailable(AiService::Codex);
            codex.has_data = true;
            codex.secondary.percent = 67;
            codex.secondary.detail_text = "67% Left".into();
            let usage = vec![codex; n];
            for side in [DockSide::Left, DockSide::Right] {
                for scale in [1.0, 1.25, 1.5, 2.0] {
                    let frame = r.render(&usage, side, Some(n - 1), true, scale, false, 34.0);
                    let card = frame
                        .hits
                        .iter()
                        .find(|h| h.action == Action::Card)
                        .unwrap();
                    assert!(card.y >= 8.0);
                    assert_eq!(card.y + card.h, height(n) - 8.0);
                    for hit in frame
                        .hits
                        .iter()
                        .filter(|h| !matches!(h.action, Action::Ring(_)))
                    {
                        assert!(hit.y >= card.y && hit.y + hit.h <= card.y + card.h);
                    }
                    // Card content stays fixed while the pointer follows the shifted ring.
                    let normal = r.render(&usage, side, Some(n - 1), true, scale, false, 0.0);
                    for y in
                        ((card.y + 15.0) * scale) as u32..((card.y + card.h - 15.0) * scale) as u32
                    {
                        for x in ((card.x + 2.0) * scale) as u32
                            ..((card.x + card.w - 2.0) * scale) as u32
                        {
                            assert_eq!(frame.pixmap.pixel(x, y), normal.pixmap.pixel(x, y));
                        }
                    }
                    // Rasterize the last line independently to verify every text pixel survives.
                    let mut expected = Canvas {
                        pix: Pixmap::new(frame.pixmap.width(), frame.pixmap.height() + 64).unwrap(),
                        scale,
                    };
                    expected.pix.fill(Color::from_rgba8(19, 22, 29, 255));
                    let background = expected.pix.pixel(0, 0).unwrap();
                    expected.text(
                        &r.regular,
                        "67% Left",
                        card.x + 15.0,
                        card.y + 161.0,
                        11.0,
                        remaining_color(67),
                    );
                    let mut text_pixels = 0;
                    for (i, glyph) in expected.pix.pixels().iter().enumerate() {
                        if *glyph != background {
                            let y = i as u32 / expected.pix.width();
                            assert!(y < frame.pixmap.height());
                            assert_eq!(
                                frame.pixmap.pixel(i as u32 % expected.pix.width(), y),
                                Some(*glyph)
                            );
                            text_pixels += 1;
                        }
                    }
                    assert!(text_pixels > 0);
                }
            }
        }
    }

    #[test]
    fn docked_notch_rings_labels_and_handles_shift_and_clip() {
        let r = Renderer::new().expect("system font");
        for side in [DockSide::Left, DockSide::Right] {
            for scale in [1.0, 1.5, 2.0] {
                let usage = vec![AiUsage::unavailable(AiService::Codex); 2];
                let normal = r.render(&usage, side, None, false, scale, false, 0.0);
                for shift in [-24.0, 10.0, 34.0] {
                    let frame = r.render(&usage, side, None, false, scale, false, shift);
                    for (hit, original) in frame.hits.iter().zip(&normal.hits) {
                        assert_eq!(hit.y, original.y + shift);
                    }
                    // Compare ring/icon/label pixels away from the clipped notch outline.
                    let cx = if side == DockSide::Left { 32.0 } else { 328.0 };
                    for cy in [54.0, 134.0] {
                        for source_y in ((cy - 24.0) * scale) as u32..((cy + 47.0) * scale) as u32 {
                            let y = source_y as i32 + (shift * scale) as i32;
                            if !(0..frame.pixmap.height() as i32).contains(&y) {
                                continue;
                            }
                            for x in ((cx - 24.0) * scale) as u32..((cx + 24.0) * scale) as u32 {
                                assert_eq!(
                                    frame.pixmap.pixel(x, y as u32),
                                    normal.pixmap.pixel(x, source_y)
                                );
                            }
                        }
                    }
                    let adjusted = r.render(&usage, side, None, false, scale, true, shift);
                    for y in [
                        (16.0 + shift + 5.0).max(8.0) + 3.0,
                        (224.0 + shift - 5.0).min(232.0) - 3.0,
                    ] {
                        let p = adjusted
                            .pixmap
                            .pixel((cx * scale) as u32, (y * scale) as u32)
                            .unwrap();
                        assert_eq!(
                            (p.red(), p.green(), p.blue(), p.alpha()),
                            (56, 189, 248, 255)
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn adjusting_suppresses_card_and_draws_cyan_handles_and_edge() {
        let r = Renderer::new().expect("system font");
        for n in [1, 2, 3] {
            let usage = vec![AiUsage::unavailable(AiService::Codex); n];
            for side in [DockSide::Left, DockSide::Right] {
                for scale in [1.0, 1.5, 2.0] {
                    let frame = r.render(&usage, side, Some(0), true, scale, true, 0.0);
                    let closed = r.render(&usage, side, None, false, scale, true, 0.0);
                    assert_eq!(frame.pixmap.data(), closed.pixmap.data());
                    assert!(
                        frame
                            .hits
                            .iter()
                            .all(|h| matches!(h.action, Action::Ring(_)))
                    );
                    let top = (height(n) - (48.0 + n as f32 * 80.0)) / 2.0;
                    let cx = if side == DockSide::Left { 32.0 } else { 328.0 };
                    // Both triangles have a solid cyan interior.
                    for y in [top + 8.0, height(n) - top - 8.0] {
                        let p = frame
                            .pixmap
                            .pixel((cx * scale) as u32, (y * scale) as u32)
                            .unwrap();
                        assert_eq!(
                            (p.red(), p.green(), p.blue(), p.alpha()),
                            (56, 189, 248, 255)
                        );
                    }
                    // The formerly dark inner edge now has a bright blue highlight.
                    let edge_x = if side == DockSide::Left { 64.0 } else { 296.0 };
                    let p = frame
                        .pixmap
                        .pixel((edge_x * scale) as u32, (height(n) * scale / 2.0) as u32)
                        .unwrap();
                    assert!(p.blue() > 100 && p.green() > p.red() * 2);
                    let card_x = if side == DockSide::Left { 200.0 } else { 150.0 };
                    assert_eq!(
                        frame
                            .pixmap
                            .pixel((card_x * scale) as u32, (100.0 * scale) as u32)
                            .unwrap()
                            .alpha(),
                        0
                    );
                }
            }
        }
    }

    #[test]
    fn filtered_layout_and_hitboxes_resize_with_available_services() {
        let r = Renderer::new().expect("system font");
        let mut usages: Vec<_> = [AiService::Gemini, AiService::Codex, AiService::Claude]
            .into_iter()
            .map(AiUsage::unavailable)
            .collect();
        for available in [0, 1, 2, 3] {
            for (i, u) in usages.iter_mut().enumerate() {
                u.has_data = i < available;
            }
            let visible = visible_usages(&usages);
            let n = available.max(1);
            for side in [DockSide::Left, DockSide::Right] {
                let frame = r.render(&visible, side, Some(n - 1), false, 1.0, false, 0.0);
                assert_eq!(frame.pixmap.height(), height(n) as u32);
                let rings: Vec<_> = frame
                    .hits
                    .iter()
                    .filter(|h| matches!(h.action, Action::Ring(_)))
                    .collect();
                assert_eq!(rings.len(), n);
                for (i, h) in rings.iter().enumerate() {
                    assert_eq!(h.action, Action::Ring(i));
                    assert!(h.y >= 0.0 && h.y + h.h <= height(n));
                    assert!(h.contains(h.x + h.w / 2.0, h.y + h.h / 2.0));
                }
                if n == 2 {
                    assert_eq!(frame.pixmap.height(), 240);
                    let x = if side == DockSide::Left { 32 } else { 328 };
                    assert_eq!(frame.pixmap.pixel(x, 14).unwrap().alpha(), 0);
                    assert_eq!(frame.pixmap.pixel(x, 17).unwrap().alpha(), 255);
                    assert_eq!(frame.pixmap.pixel(x, 223).unwrap().alpha(), 255);
                    assert_eq!(frame.pixmap.pixel(x, 226).unwrap().alpha(), 0);
                }
            }
        }
    }

    #[test]
    fn ring_labels_draw_centered_white_current_percent_or_placeholder() {
        let r = Renderer::new().expect("system font");
        for side in [DockSide::Left, DockSide::Right] {
            let cx = if side == DockSide::Left { 32.0 } else { 328.0 };
            for (has_data, percent, label) in [
                (true, 0, "0%"),
                (true, 62, "62%"),
                (true, 28, "28%"),
                (true, 100, "100%"),
                (false, 62, "--"),
            ] {
                let mut u = AiUsage::unavailable(AiService::Gemini);
                u.has_data = has_data;
                u.current.percent = percent;
                u.secondary.percent = 99;
                let frame = r.render(&[u], side, None, false, 1.0, false, 0.0);
                let cy = (height(1) - 128.0) / 2.0 + 38.0;
                let mut expected = Canvas {
                    pix: Pixmap::new(360, 208).unwrap(),
                    scale: 1.0,
                };
                expected.pix.fill(Color::from_rgba8(10, 11, 14, 255));
                let width: f32 = label
                    .chars()
                    .map(|ch| r.bold.metrics(ch, 12.0).advance_width)
                    .sum();
                expected.text(
                    &r.bold,
                    label,
                    cx - width / 2.0,
                    cy + 43.0,
                    12.0,
                    [255, 255, 255],
                );
                let mut bright_pixels = 0;
                for y in (cy as u32 + 26)..(cy as u32 + 47) {
                    for x in (cx as u32 - 25)..(cx as u32 + 25) {
                        let pixel = frame.pixmap.pixel(x, y).unwrap();
                        assert_eq!(pixel, expected.pix.pixel(x, y).unwrap());
                        bright_pixels += usize::from(pixel.red() > 100);
                    }
                }
                assert!(bright_pixels > 0);
            }
        }
    }
    #[test]
    fn render_layouts() {
        let Ok(r) = Renderer::new() else {
            return;
        };
        let usage = vec![
            AiUsage::unavailable(AiService::Gemini),
            AiUsage::unavailable(AiService::Codex),
        ];
        for side in [DockSide::Right, DockSide::Left] {
            for selected in [None, Some(0), Some(1)] {
                for scale in [1.0, 1.5, 2.0] {
                    let frame = r.render(&usage, side, selected, true, scale, false, 0.0);
                    assert_eq!(frame.pixmap.width(), (360.0 * scale) as u32);
                    assert_eq!(frame.pixmap.height(), (240.0 * scale) as u32);
                    assert!(frame.pixmap.data().iter().any(|x| *x != 0));
                }
            }
        }
    }
    #[test]
    fn single_service_and_hitboxes() {
        let Ok(r) = Renderer::new() else {
            return;
        };
        for n in [1, 3] {
            let usage: Vec<_> = [AiService::Gemini, AiService::Codex, AiService::Claude]
                .into_iter()
                .take(n)
                .map(|s| {
                    let mut u = AiUsage::unavailable(s);
                    u.has_data = true;
                    u.current.percent = 100;
                    u.secondary.percent = 31;
                    u
                })
                .collect();
            for side in [DockSide::Left, DockSide::Right] {
                let frame = r.render(&usage, side, Some(n - 1), false, 1.0, false, 0.0);
                for action in [
                    Action::Refresh,
                    Action::Side,
                    Action::Monitor,
                    Action::Pin,
                    Action::Quit,
                ] {
                    let hit = frame.hits.iter().find(|h| h.action == action).unwrap();
                    assert!(
                        hit.x >= 0.0
                            && hit.y >= 0.0
                            && hit.x + hit.w <= 360.0
                            && hit.y + hit.h <= height(n)
                    );
                    assert_eq!(
                        frame
                            .hits
                            .iter()
                            .rev()
                            .find(|h| h.contains(hit.x + hit.w / 2.0, hit.y + hit.h / 2.0))
                            .unwrap()
                            .action,
                        action
                    );
                }
                assert_eq!(frame.pixmap.pixel(180, 0).unwrap().alpha(), 0);
            }
        }
    }
}
