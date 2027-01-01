//! Draws a card into a 32-bit bitmap with Direct2D software rendering.
//! No GPU device. All factories are freed after each draw.

use super::{
    place,
    theme::{self, Rgba},
};
use crate::model::Kind;
use windows::{
    core::{w, Result},
    Foundation::Numerics::Vector2,
    Win32::{
        Foundation::RECT,
        Graphics::{
            Direct2D::{Common::*, *},
            DirectWrite::*,
            Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
            Gdi::*,
        },
    },
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tone {
    Normal,
    Low,
    Critical,
    Charging,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Value {
    Percent(u8),
    Text(String),
    None,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Row {
    pub kind: Kind,
    pub name: String,
    pub status: Option<String>,
    pub value: Value,
    pub tone: Tone,
}

impl Row {
    fn bar_top(&self) -> i32 {
        if self.status.is_some() {
            theme::BAR_TOP
        } else {
            theme::BAR_TOP_NO_STATUS
        }
    }

    fn height(&self) -> i32 {
        if self.status.is_some() || matches!(self.value, Value::Percent(_)) {
            self.bar_top() + theme::BAR_HEIGHT
        } else {
            theme::ICON_SIZE
        }
    }
}

/// A bitmap in a memory DC. It is freed on drop.
pub struct Surface {
    pub dc: HDC,
    bitmap: HBITMAP,
    pub width: i32,
    pub height: i32,
}

impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteDC(self.dc);
            let _ = DeleteObject(self.bitmap.into());
        }
    }
}

fn color(c: Rgba) -> D2D1_COLOR_F {
    let Rgba(rgb, a) = c;
    D2D1_COLOR_F {
        r: ((rgb >> 16) & 0xFF) as f32 / 255.0,
        g: ((rgb >> 8) & 0xFF) as f32 / 255.0,
        b: (rgb & 0xFF) as f32 / 255.0,
        a,
    }
}

fn tone_color(tone: Tone) -> Rgba {
    match tone {
        Tone::Normal => theme::TEXT,
        Tone::Low => theme::AMBER,
        Tone::Critical => theme::RED,
        Tone::Charging => theme::GREEN,
    }
}

fn rect(left: f32, top: f32, right: f32, bottom: f32) -> D2D_RECT_F {
    D2D_RECT_F { left, top, right, bottom }
}

fn utf16(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

struct Painter {
    rt: ID2D1DCRenderTarget,
    dw: IDWriteFactory,
    family: &'static str,
}

impl Painter {
    fn brush(&self, c: Rgba) -> Result<ID2D1SolidColorBrush> {
        unsafe { self.rt.CreateSolidColorBrush(&color(c), None) }
    }

    fn format(
        &self,
        size: f32,
        weight: DWRITE_FONT_WEIGHT,
        align: DWRITE_TEXT_ALIGNMENT,
    ) -> Result<IDWriteTextFormat> {
        unsafe {
            let family = utf16(&format!("{}\0", self.family));
            let format = self.dw.CreateTextFormat(
                windows::core::PCWSTR(family.as_ptr()),
                None,
                weight,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                w!("en-us"),
            )?;
            format.SetTextAlignment(align)?;
            format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            let trimming = DWRITE_TRIMMING {
                granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                ..Default::default()
            };
            let sign = self.dw.CreateEllipsisTrimmingSign(&format)?;
            format.SetTrimming(&trimming, &sign)?;
            Ok(format)
        }
    }

    /// Draws one line of text. `tabular` keeps all digits the same width.
    fn text(
        &self,
        text: &str,
        format: &IDWriteTextFormat,
        area: D2D_RECT_F,
        c: Rgba,
        tabular: bool,
    ) -> Result<()> {
        unsafe {
            let chars = utf16(text);
            let layout = self.dw.CreateTextLayout(
                &chars,
                format,
                area.right - area.left,
                area.bottom - area.top,
            )?;
            if tabular {
                let typography = self.dw.CreateTypography()?;
                typography.AddFontFeature(DWRITE_FONT_FEATURE {
                    nameTag: DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES,
                    parameter: 1,
                })?;
                layout.SetTypography(
                    &typography,
                    DWRITE_TEXT_RANGE { startPosition: 0, length: chars.len() as u32 },
                )?;
            }
            let brush = self.brush(c)?;
            self.rt.DrawTextLayout(
                Vector2 { x: area.left, y: area.top },
                &layout,
                &brush,
                D2D1_DRAW_TEXT_OPTIONS_NONE,
            );
            Ok(())
        }
    }

    fn icon(&self, kind: Kind, x: f32, y: f32, c: Rgba) -> Result<()> {
        unsafe {
            let brush = self.brush(c)?;
            let s = theme::ICON_STROKE;
            let round = |l: f32, t: f32, r: f32, b: f32, radius: f32| D2D1_ROUNDED_RECT {
                rect: rect(x + l, y + t, x + r, y + b),
                radiusX: radius,
                radiusY: radius,
            };
            let at = |px: f32, py: f32| Vector2 { x: x + px, y: y + py };
            match kind {
                Kind::Controller => {
                    self.rt.DrawRoundedRectangle(
                        &round(2.0, 6.0, 22.0, 18.0, 6.0),
                        &brush,
                        s,
                        None,
                    );
                    self.rt.DrawLine(at(7.0, 10.0), at(7.0, 14.0), &brush, s, None);
                    self.rt.DrawLine(at(5.0, 12.0), at(9.0, 12.0), &brush, s, None);
                    self.rt.FillEllipse(&ellipse(at(16.0, 10.0), 1.25), &brush);
                    self.rt.FillEllipse(&ellipse(at(18.5, 13.0), 1.25), &brush);
                }
                Kind::Headphones => {
                    let arc = self.factory()?.CreatePathGeometry()?;
                    let sink = arc.Open()?;
                    sink.BeginFigure(at(4.0, 14.0), D2D1_FIGURE_BEGIN_HOLLOW);
                    sink.AddArc(&D2D1_ARC_SEGMENT {
                        point: at(20.0, 14.0),
                        size: D2D_SIZE_F { width: 8.0, height: 8.0 },
                        rotationAngle: 0.0,
                        sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                        arcSize: D2D1_ARC_SIZE_SMALL,
                    });
                    sink.EndFigure(D2D1_FIGURE_END_OPEN);
                    sink.Close()?;
                    self.rt.DrawGeometry(&arc, &brush, s, None);
                    self.rt.FillRoundedRectangle(&round(3.0, 13.0, 7.0, 20.0, 2.0), &brush);
                    self.rt.FillRoundedRectangle(&round(17.0, 13.0, 21.0, 20.0, 2.0), &brush);
                }
                Kind::Mouse => {
                    self.rt.DrawRoundedRectangle(
                        &round(6.0, 3.0, 18.0, 21.0, 6.0),
                        &brush,
                        s,
                        None,
                    );
                    self.rt.DrawLine(at(12.0, 3.0), at(12.0, 10.0), &brush, s, None);
                    self.rt.DrawLine(at(6.0, 10.0), at(18.0, 10.0), &brush, s, None);
                }
                Kind::Keyboard => {
                    self.rt.DrawRoundedRectangle(
                        &round(2.0, 6.0, 22.0, 18.0, 3.0),
                        &brush,
                        s,
                        None,
                    );
                    for px in [6.0, 10.0, 14.0, 18.0] {
                        self.rt.FillEllipse(&ellipse(at(px, 10.0), 0.9), &brush);
                    }
                    self.rt.DrawLine(at(7.0, 14.5), at(17.0, 14.5), &brush, s, None);
                }
                Kind::Other => {
                    self.rt.DrawRoundedRectangle(
                        &round(3.0, 8.0, 19.0, 16.0, 2.0),
                        &brush,
                        s,
                        None,
                    );
                    self.rt.FillRectangle(&rect(x + 19.0, y + 10.5, x + 21.0, y + 13.5), &brush);
                }
            }
            Ok(())
        }
    }

    fn factory(&self) -> Result<ID2D1Factory> {
        unsafe { self.rt.GetFactory() }
    }

    fn row(&self, row: &Row, left: f32, top: f32, right: f32) -> Result<()> {
        let accent = tone_color(row.tone);
        let text_x = left + theme::TEXT_LEFT as f32;
        let value_x = right - theme::VALUE_WIDTH as f32;
        let icon_top = top + (row.height() - theme::ICON_SIZE) as f32 / 2.0;
        self.icon(row.kind, left, icon_top, accent)?;

        let name = self.format(
            theme::NAME_SIZE,
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
            DWRITE_TEXT_ALIGNMENT_LEADING,
        )?;
        let name_area = rect(
            text_x,
            top + theme::NAME_TOP as f32,
            value_x - 8.0,
            top + (theme::NAME_TOP + theme::NAME_HEIGHT) as f32,
        );
        self.text(&row.name, &name, name_area, theme::TEXT, false)?;

        if let Some(status) = &row.status {
            let small = self.format(
                theme::STATUS_SIZE,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_TEXT_ALIGNMENT_LEADING,
            )?;
            let area = rect(
                text_x,
                top + theme::STATUS_TOP as f32,
                right,
                top + (theme::STATUS_TOP + theme::STATUS_HEIGHT) as f32,
            );
            self.text(status, &small, area, theme::TEXT_DIM, false)?;
        }

        let value_area = rect(value_x, top, right, top + theme::NAME_HEIGHT as f32 + 4.0);
        match &row.value {
            Value::Percent(p) => {
                let format = self.format(
                    theme::VALUE_SIZE,
                    DWRITE_FONT_WEIGHT_SEMI_BOLD,
                    DWRITE_TEXT_ALIGNMENT_TRAILING,
                )?;
                self.text(&format!("{p}%"), &format, value_area, accent, true)?;
                self.bar(text_x, right, top + row.bar_top() as f32, *p, accent)?;
            }
            Value::Text(text) => {
                let format = self.format(
                    theme::NAME_SIZE,
                    DWRITE_FONT_WEIGHT_NORMAL,
                    DWRITE_TEXT_ALIGNMENT_TRAILING,
                )?;
                self.text(text, &format, value_area, theme::TEXT_DIM, false)?;
            }
            Value::None => {}
        }
        Ok(())
    }

    fn bar(&self, left: f32, right: f32, top: f32, percent: u8, c: Rgba) -> Result<()> {
        unsafe {
            let h = theme::BAR_HEIGHT as f32;
            let radius = h / 2.0;
            let track = self.brush(theme::TRACK)?;
            let shape = |r: f32| D2D1_ROUNDED_RECT {
                rect: rect(left, top, r, top + h),
                radiusX: radius,
                radiusY: radius,
            };
            self.rt.FillRoundedRectangle(&shape(right), &track);
            let fill = (right - left) * f32::from(percent.min(100)) / 100.0;
            if fill > 0.0 {
                // A fill below one radius would look like a dot.
                let brush = self.brush(c)?;
                self.rt.FillRoundedRectangle(&shape(left + fill.max(h)), &brush);
            }
            Ok(())
        }
    }
}

fn ellipse(center: Vector2, radius: f32) -> D2D1_ELLIPSE {
    D2D1_ELLIPSE { point: center, radiusX: radius, radiusY: radius }
}

/// Picks the first font family that is installed.
fn pick_family(dw: &IDWriteFactory) -> &'static str {
    unsafe {
        let mut collection = None;
        if dw.GetSystemFontCollection(&mut collection, false).is_ok() {
            if let Some(collection) = collection {
                for name in theme::FONTS {
                    let wide = utf16(&(name.to_string() + "\0"));
                    let (mut index, mut exists) = (0u32, windows::core::BOOL(0));
                    if collection
                        .FindFamilyName(
                            windows::core::PCWSTR(wide.as_ptr()),
                            &mut index,
                            &mut exists,
                        )
                        .is_ok()
                        && exists.as_bool()
                    {
                        return name;
                    }
                }
            }
        }
        theme::FONTS[theme::FONTS.len() - 1]
    }
}

/// Draws a card for `rows`. `dpi` is the dpi of the target monitor.
pub fn draw(rows: &[Row], dpi: u32) -> Result<Surface> {
    unsafe {
        let logical_w = theme::CARD_WIDTH;
        let heights: Vec<i32> = rows.iter().map(Row::height).collect();
        let logical_h = place::card_height(&heights);
        let (width, height) = (place::scale(logical_w, dpi), place::scale(logical_h, dpi));

        let dc = CreateCompatibleDC(None);
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let bitmap = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0)?;
        SelectObject(dc, bitmap.into());
        let surface = Surface { dc, bitmap, width, height };

        let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
        let props = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            ..Default::default()
        };
        let rt = factory.CreateDCRenderTarget(&props)?;
        rt.BindDC(dc, &RECT { left: 0, top: 0, right: width, bottom: height })?;
        rt.SetDpi(dpi as f32, dpi as f32);
        rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
        let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
        let painter = Painter { family: pick_family(&dw), rt, dw };

        painter.rt.BeginDraw();
        painter.rt.Clear(None);
        let (w, h) = (logical_w as f32, logical_h as f32);
        let half = theme::BORDER_WIDTH / 2.0;
        let card = D2D1_ROUNDED_RECT {
            rect: rect(half, half, w - half, h - half),
            radiusX: theme::CARD_RADIUS,
            radiusY: theme::CARD_RADIUS,
        };
        painter.rt.FillRoundedRectangle(&card, &painter.brush(theme::CARD)?);
        painter.rt.DrawRoundedRectangle(
            &card,
            &painter.brush(theme::BORDER)?,
            theme::BORDER_WIDTH,
            None,
        );

        let pad = theme::PADDING as f32;
        let mut top = pad;
        for row in rows {
            painter.row(row, pad, top, w - pad)?;
            top += (row.height() + theme::ROW_GAP) as f32;
        }
        painter.rt.EndDraw(None, None)?;
        Ok(surface)
    }
}
