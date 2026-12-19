use std::{collections::HashMap, sync::Arc};

use glyphon::{
    Attrs, Buffer, Cache, ColorMode, Family, FontSystem, Metrics, Resolution, Shaping, SwashCache,
    TextArea, TextAtlas, TextBounds, TextRenderer, Viewport, Weight, Wrap,
};
use knave_ui::{Rect, TextAlign, TextSpan, TextStyle, TextWrap, Transform2D};
use unicode_segmentation::UnicodeSegmentation;

// Each element can hold a measuring layout and a drawing layout, and ellipsis
// adds candidates. A smaller budget makes every relayout of a full scene
// reshape its text from scratch.
const MAX_CACHED_LAYOUTS: usize = 4 * knave_ui::toolkit::MAX_ELEMENTS;
const MAX_LAYOUT_CACHE_BYTES: usize = 32 * 1024 * 1024;
const MAX_CACHED_TEXT_BYTES: usize = 16 * 1024;
const MAX_TEXT_RENDERERS: usize = knave_ui::toolkit::MAX_ELEMENTS;
const MAX_FRAME_TEXT_BYTES: usize = 512 * 1024;
const MAX_FONT_FAMILY_BYTES: usize = 256;

#[derive(Debug)]
pub(crate) enum TextPassError {
    Glyphon(glyphon::PrepareError),
    TooManyRuns,
    UnsupportedTransform,
    TextBytesExceeded,
    FontFamilyTooLong,
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
struct LayoutKey {
    text: String,
    spans: Vec<TextSpan>,
    family: String,
    width: u32,
    height: u32,
    font_size: u32,
    line_height: u32,
    weight: u16,
    font_style: knave_ui::FontStyle,
    wrap: TextWrap,
    align: TextAlign,
}

impl LayoutKey {
    fn new(text: &str, spans: Option<&[TextSpan]>, style: &TextStyle, bounds: Rect) -> Self {
        Self {
            text: text.to_owned(),
            spans: spans.unwrap_or_default().to_vec(),
            family: style.font_family.clone(),
            width: sane_dimension(bounds.width).to_bits(),
            height: sane_dimension(bounds.height).to_bits(),
            font_size: sane_font_metric(style.font_size).to_bits(),
            line_height: sane_font_metric(style.line_height).to_bits(),
            weight: style.weight.clamp(1, 1000),
            font_style: style.font_style,
            wrap: style.wrap,
            align: style.align,
        }
    }

    fn estimated_bytes(&self) -> usize {
        (self.text.len() + self.spans.iter().map(|s| s.text.len()).sum::<usize>())
            .saturating_mul(64)
            .saturating_add(self.family.len())
            .saturating_add(std::mem::size_of::<Buffer>())
    }
}

struct CachedLayout {
    buffer: Arc<Buffer>,
    measured: Option<knave_ui::toolkit::TextLayout>,
    bytes: usize,
    last_used: u64,
}

/// Glyphon/Cosmic Text integration. One font database and glyph atlas are kept
/// for the lifetime of the renderer; text areas are cached within a fixed budget.
pub(super) struct TextPass {
    font_system: FontSystem,
    swash_cache: SwashCache,
    atlas: TextAtlas,
    web_atlas: TextAtlas,
    viewport: Viewport,
    renderers: Vec<TextRenderer>,
    web_renderers: Vec<TextRenderer>,
    layouts: HashMap<LayoutKey, CachedLayout>,
    layout_bytes: usize,
    clock: u64,
    active_runs: usize,
    frame_text_bytes: usize,
}

pub(super) struct TextItem<'a> {
    pub bounds: Rect,
    pub text: &'a str,
    pub spans: Option<&'a [TextSpan]>,
    pub style: &'a TextStyle,
    pub transform: Transform2D,
    pub clip: Option<Rect>,
}

impl TextPass {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        let cache = Cache::new(device);
        let atlas = TextAtlas::new(device, queue, &cache, format);
        let web_format = match format {
            wgpu::TextureFormat::Rgba8UnormSrgb => wgpu::TextureFormat::Rgba8Unorm,
            wgpu::TextureFormat::Bgra8UnormSrgb => wgpu::TextureFormat::Bgra8Unorm,
            _ => format,
        };
        let web_atlas =
            TextAtlas::with_color_mode(device, queue, &cache, web_format, ColorMode::Web);
        let viewport = Viewport::new(device, &cache);
        Self {
            font_system: system_fonts(),
            swash_cache: SwashCache::new(),
            atlas,
            web_atlas,
            viewport,
            renderers: Vec::new(),
            web_renderers: Vec::new(),
            layouts: HashMap::new(),
            layout_bytes: 0,
            clock: 0,
            active_runs: 0,
            frame_text_bytes: 0,
        }
    }

    pub fn begin_frame(&mut self, queue: &wgpu::Queue, size: (u32, u32)) {
        self.atlas.trim();
        self.web_atlas.trim();
        self.viewport.update(
            queue,
            Resolution {
                width: size.0.max(1),
                height: size.1.max(1),
            },
        );
        self.active_runs = 0;
        self.frame_text_bytes = 0;
    }

    pub fn prepare_run(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        items: &[TextItem<'_>],
        color_mode: ColorMode,
    ) -> Result<usize, TextPassError> {
        if items
            .iter()
            .any(|item| item.style.font_family.len() > MAX_FONT_FAMILY_BYTES)
        {
            return Err(TextPassError::FontFamilyTooLong);
        }
        let run_text_bytes = items
            .iter()
            .try_fold(0usize, |total, item| {
                total.checked_add(
                    item.text.len()
                        + item
                            .spans
                            .unwrap_or_default()
                            .iter()
                            .map(|s| s.text.len())
                            .sum::<usize>(),
                )
            })
            .ok_or(TextPassError::TextBytesExceeded)?;
        self.frame_text_bytes = self
            .frame_text_bytes
            .checked_add(run_text_bytes)
            .filter(|bytes| *bytes <= MAX_FRAME_TEXT_BYTES)
            .ok_or(TextPassError::TextBytesExceeded)?;
        let viewport_size = self.viewport.resolution();
        let mut prepared = Vec::with_capacity(items.len());
        for item in items {
            let Some(area) = prepared_area(item, viewport_size.width, viewport_size.height)? else {
                continue;
            };
            let key = LayoutKey::new(item.text, item.spans, item.style, item.bounds);
            self.clock = self.clock.wrapping_add(1);
            let buffer_key = if let Some(layout) = self.layouts.get_mut(&key) {
                layout.last_used = self.clock;
                Arc::clone(&layout.buffer)
            } else {
                let buffer = Arc::new(create_buffer(&mut self.font_system, item));
                self.insert_layout(key, Arc::clone(&buffer));
                let top = area.top
                    + single_line_vertical_offset(&buffer, sane_dimension(item.bounds.height))
                        * area.scale;
                prepared.push(PreparedArea {
                    buffer,
                    left: area.left,
                    top,
                    scale: area.scale,
                    bounds: area.clip,
                    color: glyphon::Color::rgba(
                        item.style.color.red,
                        item.style.color.green,
                        item.style.color.blue,
                        item.style.color.alpha,
                    ),
                });
                continue;
            };
            let top = area.top
                + single_line_vertical_offset(&buffer_key, sane_dimension(item.bounds.height))
                    * area.scale;
            prepared.push(PreparedArea {
                buffer: buffer_key,
                left: area.left,
                top,
                scale: area.scale,
                bounds: area.clip,
                color: glyphon::Color::rgba(
                    item.style.color.red,
                    item.style.color.green,
                    item.style.color.blue,
                    item.style.color.alpha,
                ),
            });
        }

        if prepared.is_empty() {
            return Ok(usize::MAX);
        }

        let run_index = self.active_runs;
        if run_index >= MAX_TEXT_RENDERERS {
            return Err(TextPassError::TooManyRuns);
        }
        if color_mode == ColorMode::Web {
            while self.web_renderers.len() <= run_index {
                self.web_renderers.push(TextRenderer::new(
                    &mut self.web_atlas,
                    device,
                    wgpu::MultisampleState::default(),
                    None,
                ));
            }
        } else {
            while self.renderers.len() <= run_index {
                self.renderers.push(TextRenderer::new(
                    &mut self.atlas,
                    device,
                    wgpu::MultisampleState::default(),
                    None,
                ));
            }
        }
        let Self {
            font_system,
            swash_cache,
            atlas,
            web_atlas,
            viewport,
            renderers,
            web_renderers,
            ..
        } = self;
        let areas = prepared.iter().map(|area| TextArea {
            buffer: &area.buffer,
            left: area.left,
            top: area.top,
            scale: area.scale,
            bounds: area.bounds,
            default_color: area.color,
            custom_glyphs: &[],
        });
        let (atlas, renderers) = if color_mode == ColorMode::Web {
            (web_atlas, web_renderers)
        } else {
            (atlas, renderers)
        };
        renderers[run_index]
            .prepare(
                device,
                queue,
                font_system,
                atlas,
                viewport,
                areas,
                swash_cache,
            )
            .map_err(TextPassError::Glyphon)?;
        self.active_runs += 1;
        Ok(run_index)
    }

    pub fn measure(
        &mut self,
        text: &str,
        spans: Option<&[TextSpan]>,
        style: &TextStyle,
        width: f32,
    ) -> knave_ui::toolkit::TextLayout {
        let item = TextItem {
            bounds: Rect::new(0.0, 0.0, width, 16384.0),
            text,
            spans,
            style,
            transform: Transform2D::IDENTITY,
            clip: None,
        };
        let key = LayoutKey::new(text, spans, style, item.bounds);
        self.clock = self.clock.wrapping_add(1);
        let buffer = if let Some(layout) = self.layouts.get_mut(&key) {
            layout.last_used = self.clock;
            if let Some(measured) = &layout.measured {
                return measured.clone();
            }
            Arc::clone(&layout.buffer)
        } else {
            let buffer = Arc::new(create_buffer(&mut self.font_system, &item));
            self.insert_layout(key.clone(), Arc::clone(&buffer));
            buffer
        };
        let content = spans.map(|spans| spans.iter().map(|s| s.text.as_str()).collect::<String>());
        let text = content.as_deref().unwrap_or(text);
        let measured = measured_layout(&buffer, text, style);
        self.cache_measurement(&key, measured.clone());
        measured
    }

    pub fn render<'a>(
        &'a self,
        run: usize,
        color_mode: ColorMode,
        pass: &mut wgpu::RenderPass<'a>,
    ) -> Result<(), glyphon::RenderError> {
        if color_mode == ColorMode::Web {
            self.web_renderers[run].render(&self.web_atlas, &self.viewport, pass)
        } else {
            self.renderers[run].render(&self.atlas, &self.viewport, pass)
        }
    }

    fn insert_layout(&mut self, key: LayoutKey, buffer: Arc<Buffer>) {
        let text_bytes = key.text.len().saturating_add(
            key.spans
                .iter()
                .fold(0usize, |sum, span| sum.saturating_add(span.text.len())),
        );
        let bytes = key.estimated_bytes();
        if text_bytes > MAX_CACHED_TEXT_BYTES || bytes > MAX_LAYOUT_CACHE_BYTES {
            return;
        }
        if self.layouts.len() >= MAX_CACHED_LAYOUTS
            || self.layout_bytes.saturating_add(bytes) > MAX_LAYOUT_CACHE_BYTES
        {
            self.evict_layouts(None);
        }
        self.layout_bytes += bytes;
        self.layouts.insert(
            key,
            CachedLayout {
                buffer,
                measured: None,
                bytes,
                last_used: self.clock,
            },
        );
    }

    /// Drop least recently used layouts down to three quarters of both budgets in
    /// one sorted pass, so a full cache does not rescan itself on every insert.
    fn evict_layouts(&mut self, keep: Option<&LayoutKey>) {
        let mut by_age: Vec<_> = self
            .layouts
            .iter()
            .filter(|(key, _)| Some(*key) != keep)
            .map(|(key, layout)| (layout.last_used, key.clone()))
            .collect();
        by_age.sort_unstable_by_key(|(last_used, _)| *last_used);
        for (_, key) in by_age {
            if self.layouts.len() < MAX_CACHED_LAYOUTS * 3 / 4
                && self.layout_bytes <= MAX_LAYOUT_CACHE_BYTES * 3 / 4
            {
                break;
            }
            if let Some(layout) = self.layouts.remove(&key) {
                self.layout_bytes = self.layout_bytes.saturating_sub(layout.bytes);
            }
        }
    }
    fn cache_measurement(&mut self, key: &LayoutKey, measured: knave_ui::toolkit::TextLayout) {
        let extra = std::mem::size_of_val(&measured).saturating_add(
            measured
                .carets
                .capacity()
                .saturating_mul(std::mem::size_of::<knave_ui::toolkit::Caret>()),
        );
        if extra > MAX_LAYOUT_CACHE_BYTES {
            return;
        }
        if self
            .layouts
            .get(key)
            .is_none_or(|layout| layout.measured.is_some())
        {
            return;
        }
        if self.layout_bytes.saturating_add(extra) > MAX_LAYOUT_CACHE_BYTES {
            self.evict_layouts(Some(key));
            if self.layout_bytes.saturating_add(extra) > MAX_LAYOUT_CACHE_BYTES {
                return;
            }
        }
        if let Some(layout) = self.layouts.get_mut(key) {
            layout.bytes = layout.bytes.saturating_add(extra);
            layout.measured = Some(measured);
            self.layout_bytes = self.layout_bytes.saturating_add(extra);
        }
    }
}

struct PreparedArea {
    buffer: Arc<Buffer>,
    left: f32,
    top: f32,
    scale: f32,
    bounds: TextBounds,
    color: glyphon::Color,
}

struct PreparedGeometry {
    left: f32,
    top: f32,
    scale: f32,
    clip: TextBounds,
}

fn single_line_vertical_offset(buffer: &Buffer, bounds_height: f32) -> f32 {
    vertical_center_offset(
        buffer.layout_runs().map(|run| run.line_height),
        bounds_height,
    )
}

fn vertical_center_offset(mut line_heights: impl Iterator<Item = f32>, bounds_height: f32) -> f32 {
    let Some(line_height) = line_heights.next() else {
        return 0.0;
    };
    if line_heights.next().is_some() {
        return 0.0;
    }
    (bounds_height - line_height).max(0.0) * 0.5
}

fn prepared_area(
    item: &TextItem<'_>,
    width: u32,
    height: u32,
) -> Result<Option<PreparedGeometry>, TextPassError> {
    if !item.bounds.is_finite_positive() {
        return Ok(None);
    }
    let transform = item.transform;
    if ![
        transform.a,
        transform.b,
        transform.c,
        transform.d,
        transform.tx,
        transform.ty,
    ]
    .iter()
    .all(|value| value.is_finite())
    {
        return Ok(None);
    }
    let x_scale = (transform.a * transform.a + transform.b * transform.b).sqrt();
    let y_scale = (transform.c * transform.c + transform.d * transform.d).sqrt();
    // Glyphon supports positioned/scaled text but not arbitrary affine glyph rotation.
    if !x_scale.is_finite()
        || x_scale <= 0.0
        || (x_scale - y_scale).abs() > 0.001
        || transform.b.abs() > 0.001
        || transform.c.abs() > 0.001
        || transform.a <= 0.0
        || transform.d <= 0.0
    {
        return Err(TextPassError::UnsupportedTransform);
    }
    let origin = transform.transform_point([item.bounds.x, item.bounds.y]);
    let transformed = transform.transform_rect_bounds(item.bounds);
    if !origin[0].is_finite() || !origin[1].is_finite() || !transformed.is_finite_positive() {
        return Ok(None);
    }
    let visible = match item.clip {
        Some(clip) => match clip.intersection(transformed) {
            Some(visible) => visible,
            None => return Ok(None),
        },
        None => transformed,
    };
    let Some(visible) = visible.intersection(Rect::new(0.0, 0.0, width as f32, height as f32))
    else {
        return Ok(None);
    };
    Ok(Some(PreparedGeometry {
        left: origin[0],
        top: origin[1],
        scale: x_scale,
        clip: TextBounds {
            left: floor_to_i32(visible.x),
            top: floor_to_i32(visible.y),
            right: ceil_to_i32(visible.x + visible.width),
            bottom: ceil_to_i32(visible.y + visible.height),
        },
    }))
}

// Load Knave UI's bundled defaults before allowing desktop cursive/fantasy
// aliases and script/emoji fallback to participate.
fn system_fonts() -> FontSystem {
    let mut fonts = FontSystem::new();
    // Knave UI owns these assets; loading them here makes generic CSS families
    // deterministic for every app using the shared renderer.
    for data in [
        knave_ui::fonts::POPPINS_REGULAR,
        knave_ui::fonts::POPPINS_BOLD,
        knave_ui::fonts::NOTO_SERIF,
        knave_ui::fonts::JETBRAINS_MONO,
    ] {
        fonts.db_mut().load_font_data(data.to_vec());
    }
    fonts.db_mut().set_sans_serif_family("Poppins");
    fonts.db_mut().set_serif_family("Noto Serif");
    fonts.db_mut().set_monospace_family("JetBrains Mono");
    for generic in ["cursive", "fantasy"] {
        let Ok(output) = std::process::Command::new("fc-match")
            .args(["-f", "%{family[0]}", generic])
            .output()
        else {
            continue;
        };
        if !output.status.success() {
            continue;
        }
        let Ok(family) = String::from_utf8(output.stdout) else {
            continue;
        };
        let family = family.trim();
        if family.is_empty()
            || !fonts
                .db()
                .faces()
                .any(|face| face.families.iter().any(|(name, _)| name == family))
        {
            continue;
        }
        let db = fonts.db_mut();
        match generic {
            "cursive" => db.set_cursive_family(family),
            "fantasy" => db.set_fantasy_family(family),
            _ => unreachable!(),
        }
    }
    fonts
}

fn create_buffer(font_system: &mut FontSystem, item: &TextItem<'_>) -> Buffer {
    let font_size = sane_font_metric(item.style.font_size);
    let line_height = sane_font_metric(item.style.line_height);
    let mut buffer = Buffer::new(font_system, Metrics::new(font_size, line_height));
    buffer.set_size(
        Some(sane_dimension(item.bounds.width)),
        Some(sane_dimension(item.bounds.height)),
    );
    buffer.set_wrap(match item.style.wrap {
        TextWrap::None => Wrap::None,
        TextWrap::Word => Wrap::Word,
        TextWrap::WordOrGlyph | _ => Wrap::WordOrGlyph,
    });
    let family = match item.style.font_family.as_str() {
        "serif" => Family::Serif,
        "sans-serif" => Family::SansSerif,
        "cursive" => Family::Cursive,
        "fantasy" => Family::Fantasy,
        "monospace" => Family::Monospace,
        name => Family::Name(name),
    };
    let attrs = Attrs::new()
        .family(family)
        .style(match item.style.font_style {
            knave_ui::FontStyle::Normal => glyphon::cosmic_text::Style::Normal,
            knave_ui::FontStyle::Italic => glyphon::cosmic_text::Style::Italic,
            knave_ui::FontStyle::Oblique => glyphon::cosmic_text::Style::Oblique,
            _ => glyphon::cosmic_text::Style::Normal,
        })
        .weight(Weight(item.style.weight.clamp(1, 1000)));
    let align = match item.style.align {
        TextAlign::Start => None,
        TextAlign::Center => Some(glyphon::cosmic_text::Align::Center),
        TextAlign::End => Some(glyphon::cosmic_text::Align::End),
        _ => None,
    };
    if let Some(spans) = item.spans {
        buffer.set_rich_text(
            spans.iter().map(|span| {
                let color = resolved_span_color(span, item.style);
                let family = match span
                    .font_family
                    .as_deref()
                    .unwrap_or(&item.style.font_family)
                {
                    "serif" => Family::Serif,
                    "sans-serif" => Family::SansSerif,
                    "cursive" => Family::Cursive,
                    "fantasy" => Family::Fantasy,
                    "monospace" => Family::Monospace,
                    name => Family::Name(name),
                };
                let font_style = match span.font_style.unwrap_or(item.style.font_style) {
                    knave_ui::FontStyle::Normal => glyphon::cosmic_text::Style::Normal,
                    knave_ui::FontStyle::Italic => glyphon::cosmic_text::Style::Italic,
                    knave_ui::FontStyle::Oblique => glyphon::cosmic_text::Style::Oblique,
                    _ => glyphon::cosmic_text::Style::Normal,
                };
                let metrics = Metrics::new(
                    sane_font_metric(span.font_size.unwrap_or(item.style.font_size)),
                    sane_font_metric(span.line_height.unwrap_or(item.style.line_height)),
                );
                (
                    span.text.as_str(),
                    attrs
                        .clone()
                        .family(family)
                        .style(font_style)
                        .metrics(metrics)
                        .weight(Weight(span.weight.clamp(1, 1000)))
                        .color(glyphon::Color::rgba(
                            color.red,
                            color.green,
                            color.blue,
                            color.alpha,
                        )),
                )
            }),
            &attrs,
            Shaping::Advanced,
            align,
        );
    } else {
        buffer.set_text(item.text, &attrs, Shaping::Advanced, align);
    }
    buffer.shape_until_scroll(font_system, false);
    buffer
}

fn resolved_span_color(span: &TextSpan, style: &TextStyle) -> knave_ui::Color {
    span.color.unwrap_or(style.color)
}

fn sane_dimension(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, 16_384.0)
    } else {
        0.0
    }
}

fn sane_font_metric(value: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.5, 512.0)
    } else {
        14.0
    }
}

fn floor_to_i32(value: f32) -> i32 {
    value.floor().clamp(i32::MIN as f32, i32::MAX as f32) as i32
}

fn ceil_to_i32(value: f32) -> i32 {
    value.ceil().clamp(i32::MIN as f32, i32::MAX as f32) as i32
}

fn measured_layout(
    buffer: &Buffer,
    text: &str,
    style: &TextStyle,
) -> knave_ui::toolkit::TextLayout {
    use knave_ui::toolkit::{Caret, TextLayout};
    let mut result = TextLayout::default();
    let offsets: Vec<_> = std::iter::once(0)
        .chain(text.match_indices('\n').map(|(i, _)| i + 1))
        .collect();
    for run in buffer.layout_runs() {
        result.size[0] = result.size[0].max(run.line_w);
        result.size[1] = result.size[1].max(run.line_top + run.line_height);
        let line_offset = offsets.get(run.line_i).copied().unwrap_or(0);
        if run.glyphs.is_empty() {
            result.carets.push(Caret {
                byte: line_offset,
                x: 0.0,
                y: run.line_top,
                height: run.line_height,
            });
        }
        for glyph in run.glyphs {
            let (start, end) = if glyph.level.is_rtl() {
                (glyph.x + glyph.w, glyph.x)
            } else {
                (glyph.x, glyph.x + glyph.w)
            };
            // Match Cosmic Text's grapheme interpolation inside ligature clusters.
            let cluster = &run.text[glyph.start..glyph.end];
            let count = cluster.graphemes(true).count().max(1);
            for (position, (byte, _)) in cluster.grapheme_indices(true).enumerate() {
                result.carets.push(Caret {
                    byte: line_offset + glyph.start + byte,
                    x: start + (end - start) * position as f32 / count as f32,
                    y: run.line_top,
                    height: run.line_height,
                });
            }
            result.carets.push(Caret {
                byte: line_offset + glyph.end,
                x: end,
                y: run.line_top,
                height: run.line_height,
            });
        }
    }
    result.carets.sort_by_key(|c| c.byte);
    result.carets.dedup_by_key(|c| c.byte);
    if result.carets.is_empty() {
        result.carets.push(Caret {
            byte: 0,
            x: 0.0,
            y: 0.0,
            height: style.line_height,
        });
        result.size[1] = style.line_height;
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generic_families_resolve_to_knave_ui_bundled_fonts() {
        let mut fonts = system_fonts();
        for (family, expected) in [
            ("sans-serif", "Poppins"),
            ("serif", "Noto Serif"),
            ("monospace", "JetBrains Mono"),
        ] {
            let style = TextStyle {
                font_family: family.into(),
                ..TextStyle::default()
            };
            let item = TextItem {
                bounds: Rect::new(0.0, 0.0, 400.0, 40.0),
                text: "Knave 123",
                spans: None,
                style: &style,
                transform: Transform2D::IDENTITY,
                clip: None,
            };
            let buffer = create_buffer(&mut fonts, &item);
            let glyph = buffer
                .layout_runs()
                .flat_map(|run| run.glyphs.iter())
                .next()
                .unwrap();
            let face = fonts.db().face(glyph.font_id).unwrap();
            assert!(
                face.families.iter().any(|(name, _)| name == expected),
                "{family} resolved to {:?}",
                face.families
            );
        }
    }

    #[test]
    fn rich_text_inherits_theme_color_unless_a_span_sets_one() {
        let theme_color = knave_ui::Color::rgba(0x17, 0x23, 0x2d, 255);
        let explicit_color = knave_ui::Color::rgba(0x95, 0x26, 0x39, 255);
        let style = TextStyle {
            color: theme_color,
            ..TextStyle::default()
        };

        let inherited = TextSpan {
            text: "inherited".into(),
            color: None,
            weight: 400,
            ..Default::default()
        };
        let explicit = TextSpan {
            text: "explicit".into(),
            color: Some(explicit_color),
            weight: 700,
            ..Default::default()
        };

        assert_eq!(resolved_span_color(&inherited, &style), theme_color);
        assert_eq!(resolved_span_color(&explicit, &style), explicit_color);
    }

    #[test]
    fn text_transform_support_is_explicit() {
        let style = TextStyle::default();
        let item = TextItem {
            bounds: Rect::new(4.0, 5.0, 20.0, 10.0),
            text: "sample",
            spans: None,
            style: &style,
            transform: Transform2D::translation(2.0, 3.0).compose(Transform2D::scale(2.0, 2.0)),
            clip: None,
        };
        let area = prepared_area(&item, 100, 100).unwrap().unwrap();
        assert_eq!([area.left, area.top, area.scale], [10.0, 13.0, 2.0]);

        let rotated = TextItem {
            transform: Transform2D::rotation(0.25),
            ..item
        };
        assert!(matches!(
            prepared_area(&rotated, 100, 100),
            Err(TextPassError::UnsupportedTransform)
        ));
    }

    #[test]
    fn multiline_measurement_keeps_carets_on_empty_and_trailing_lines() {
        let mut fonts = FontSystem::new();
        let style = TextStyle {
            wrap: TextWrap::WordOrGlyph,
            ..TextStyle::default()
        };
        let item = TextItem {
            bounds: Rect::new(0.0, 0.0, 200.0, 300.0),
            text: "first\n\n",
            spans: None,
            style: &style,
            transform: Transform2D::IDENTITY,
            clip: None,
        };
        let buffer = create_buffer(&mut fonts, &item);
        let metrics = measured_layout(&buffer, item.text, &style);
        assert!(metrics.caret(6).unwrap().y > 0.0);
        assert!(metrics.caret(7).unwrap().y >= style.line_height * 2.0);
    }

    #[test]
    fn single_line_text_is_centered_in_taller_bounds() {
        assert_eq!(vertical_center_offset([18.0].into_iter(), 36.0), 9.0);
        assert_eq!(vertical_center_offset([42.0].into_iter(), 36.0), 0.0);
        assert_eq!(vertical_center_offset([18.0, 18.0].into_iter(), 36.0), 0.0);
    }
}
