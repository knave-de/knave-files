/// An 8-bit sRGB color, with straight alpha.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct Color {
    /// sRGB red channel (`0..=255`).
    pub red: u8,
    /// sRGB green channel (`0..=255`).
    pub green: u8,
    /// sRGB blue channel (`0..=255`).
    pub blue: u8,
    /// Linear straight alpha channel (`0..=255`).
    pub alpha: u8,
}

impl Color {
    /// Default dark background color (`#151D28`).
    pub const BACKGROUND: Self = Self::rgba(21, 29, 40, 255);
    /// Default accent color (`#5DADE2`).
    pub const ACCENT: Self = Self::rgba(93, 173, 226, 255);
    /// Default foreground text color (`#F0F4F8`).
    pub const TEXT: Self = Self::rgba(240, 244, 248, 255);

    /// Construct an sRGB color from 8-bit `red`, `green`, `blue`, and straight `alpha`.
    pub const fn rgba(red: u8, green: u8, blue: u8, alpha: u8) -> Self {
        Self {
            red,
            green,
            blue,
            alpha,
        }
    }

    /// Convert sRGB channels to linear-light RGBA for GPU rendering.
    pub fn to_linear_rgba(self) -> [f32; 4] {
        [
            srgb_to_linear(self.red),
            srgb_to_linear(self.green),
            srgb_to_linear(self.blue),
            f32::from(self.alpha) / 255.0,
        ]
    }
}

// Decode sRGB so GPU blending and shader math use linear-light values.
fn srgb_to_linear(channel: u8) -> f32 {
    let encoded = f32::from(channel) / 255.0;
    if encoded <= 0.04045 {
        encoded / 12.92
    } else {
        ((encoded + 0.055) / 1.055).powf(2.4)
    }
}

/// Uniform border stroke painted along all four edges of a shape.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Border {
    /// Stroke color.
    pub color: Color,
    /// Stroke width in logical pixels.
    pub width: f32,
}

/// Independent corner radii in logical pixels (`top_left`, `top_right`, `bottom_right`, `bottom_left`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CornerRadii {
    /// Top-left corner radius in logical pixels.
    pub top_left: f32,
    /// Top-right corner radius in logical pixels.
    pub top_right: f32,
    /// Bottom-right corner radius in logical pixels.
    pub bottom_right: f32,
    /// Bottom-left corner radius in logical pixels.
    pub bottom_left: f32,
}

impl CornerRadii {
    /// Construct corner radii using the same `radius` for all four corners.
    pub const fn uniform(radius: f32) -> Self {
        Self {
            top_left: radius,
            top_right: radius,
            bottom_right: radius,
            bottom_left: radius,
        }
    }
}

/// Border widths and colors for the four edges, in top/right/bottom/left order.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EdgeBorders {
    /// Top edge border.
    pub top: Border,
    /// Right edge border.
    pub right: Border,
    /// Bottom edge border.
    pub bottom: Border,
    /// Left edge border.
    pub left: Border,
}

/// Drop shadow parameters for a painted shape.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BoxShadow {
    /// Shadow color.
    pub color: Color,
    /// Horizontal offset in logical pixels.
    pub offset_x: f32,
    /// Vertical offset in logical pixels.
    pub offset_y: f32,
    /// Gaussian-like blur radius in logical pixels.
    pub blur_radius: f32,
    /// Expansion/contraction radius in logical pixels before blurring.
    pub spread: f32,
}

/// Visual paint specification for a rectangle or rounded-rectangle primitive.
#[derive(Clone, Debug, PartialEq)]
pub struct ShapePaint {
    /// Optional interior fill color.
    pub fill: Option<Color>,
    /// Optional uniform border stroke.
    pub border: Option<Border>,
    /// Optional per-edge border widths and colors.
    pub edge_borders: Option<EdgeBorders>,
    /// Corner radii in logical pixels.
    pub radii: CornerRadii,
    /// Shape opacity multiplier (`0.0..=1.0`).
    pub opacity: f32,
    /// Optional outer drop shadow.
    pub shadow: Option<BoxShadow>,
}

impl ShapePaint {
    /// Create an unbordered, sharp-cornered opaque fill shape with `color`.
    pub fn fill(color: Color) -> Self {
        Self {
            fill: Some(color),
            border: None,
            edge_borders: None,
            radii: CornerRadii::default(),
            opacity: 1.0,
            shadow: None,
        }
    }
}

impl Default for ShapePaint {
    fn default() -> Self {
        Self::fill(Color::BACKGROUND)
    }
}

/// Line-wrapping policy for text elements and control labels.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum TextWrap {
    /// Do not soft-wrap; only explicit newlines break lines.
    None,
    /// Wrap at word boundaries.
    #[default]
    Word,
    /// Wrap at word boundaries, breaking long words at grapheme clusters if needed.
    WordOrGlyph,
}

/// Horizontal text alignment within its layout bounds.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum TextAlign {
    /// Align to the leading edge (`left` in LTR text).
    #[default]
    Start,
    /// Center text horizontally.
    Center,
    /// Align to the trailing edge (`right` in LTR text).
    End,
}

/// Shared heading typography in logical pixels.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum HeadingLevel {
    /// Primary heading preset (`24px` / `32px`, weight `700`).
    H1,
    /// Section heading preset (`20px` / `28px`, weight `700`).
    H2,
    /// Subsection heading preset (`16px` / `24px`, weight `700`).
    H3,
}

/// Font slant style.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum FontStyle {
    /// Upright normal glyphs.
    #[default]
    Normal,
    /// Italic glyphs or synthetic italic when unavailable.
    Italic,
    /// Oblique (slanted) glyphs.
    Oblique,
}

/// Complete typography style used to measure and paint text.
#[derive(Clone, Debug, PartialEq)]
pub struct TextStyle {
    /// Foreground text color.
    pub color: Color,
    /// Font family name or generic CSS family (for example `"sans-serif"`, `"monospace"`).
    pub font_family: String,
    /// Font size in logical pixels.
    pub font_size: f32,
    /// Line height in logical pixels.
    pub line_height: f32,
    /// CSS font weight (`1..=1000`, typically `400` normal or `700` bold).
    pub weight: u16,
    /// Font slant style.
    pub font_style: FontStyle,
    /// Line wrapping mode.
    pub wrap: TextWrap,
    /// Horizontal alignment.
    pub align: TextAlign,
}

impl TextStyle {
    /// Bold, wrapping heading presets: H1 24/32, H2 20/28, H3 16/24
    /// (font size / line height in logical pixels).
    pub fn heading(level: HeadingLevel) -> Self {
        let (font_size, line_height) = match level {
            HeadingLevel::H1 => (24.0, 32.0),
            HeadingLevel::H2 => (20.0, 28.0),
            HeadingLevel::H3 => (16.0, 24.0),
        };
        Self {
            font_size,
            line_height,
            weight: 700,
            wrap: TextWrap::WordOrGlyph,
            ..Self::default()
        }
    }
}

impl Default for TextStyle {
    fn default() -> Self {
        Self {
            color: Color::TEXT,
            font_family: "sans-serif".into(),
            font_size: 14.0,
            line_height: 18.0,
            weight: 400,
            font_style: FontStyle::Normal,
            wrap: TextWrap::Word,
            align: TextAlign::Start,
        }
    }
}

/// How an image scales to fit inside its destination rectangle.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ImageFit {
    /// Stretch non-uniformly to fill the exact bounds.
    #[default]
    Stretch,
    /// Scale uniformly to fit entirely inside the bounds without cropping.
    Contain,
    /// Scale uniformly to cover the entire bounds, cropping excess edges.
    Cover,
}

/// Visual paint options applied when rendering a [`UiImage`](crate::UiImage).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ImageStyle {
    /// Scaling and aspect-ratio fit mode.
    pub fit: ImageFit,
    /// Image opacity multiplier (`0.0..=1.0`).
    pub opacity: f32,
    /// Uniform rounded-rectangle clip radius in logical pixels.
    pub corner_radius: f32,
}

impl Default for ImageStyle {
    fn default() -> Self {
        Self {
            fit: ImageFit::Stretch,
            opacity: 1.0,
            corner_radius: 0.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_style_uses_logical_sizes_and_real_family_name() {
        let style = TextStyle::default();
        assert_eq!(style.font_family, "sans-serif");
        assert_eq!(style.font_size, 14.0);
        assert_eq!(style.line_height, 18.0);
        assert_eq!(style.wrap, TextWrap::Word);
    }

    #[test]
    fn shape_and_image_styles_have_explicit_defaults() {
        let shape = ShapePaint::fill(Color::ACCENT);
        assert_eq!(shape.fill, Some(Color::ACCENT));
        assert_eq!(shape.opacity, 1.0);
        assert_eq!(shape.radii, CornerRadii::default());
        assert_eq!(ImageStyle::default().fit, ImageFit::Stretch);
    }

    #[test]
    fn color_converts_srgb_rgb_to_linear_but_keeps_alpha_linear() {
        let channels = Color::rgba(10, 128, 255, 128).to_linear_rgba();
        assert!((channels[0] - 0.003_035).abs() < 0.000_001);
        assert!((channels[1] - 0.215_861).abs() < 0.000_01);
        assert_eq!(channels[2], 1.0);
        assert!((channels[3] - 128.0 / 255.0).abs() < 0.000_001);
    }
}

/// A styled inline run; the paragraph supplies wrapping and alignment.
#[derive(Clone, Debug)]
pub struct TextSpan {
    /// Span text content.
    pub text: String,
    /// Optional color override; inherits paragraph color when `None`.
    pub color: Option<Color>,
    /// Font weight (`1..=1000`, defaulting to `400`).
    pub weight: u16,
    /// Optional font family override.
    pub font_family: Option<String>,
    /// Optional font slant override.
    pub font_style: Option<FontStyle>,
    /// Optional font size override in logical pixels.
    pub font_size: Option<f32>,
    /// Optional line height override in logical pixels.
    pub line_height: Option<f32>,
}
impl Default for TextSpan {
    fn default() -> Self {
        Self {
            text: String::new(),
            color: None,
            weight: 400,
            font_family: None,
            font_style: None,
            font_size: None,
            line_height: None,
        }
    }
}
impl PartialEq for TextSpan {
    fn eq(&self, other: &Self) -> bool {
        self.text == other.text
            && self.color == other.color
            && self.weight == other.weight
            && self.font_family == other.font_family
            && self.font_style == other.font_style
            && self.font_size.map(f32::to_bits) == other.font_size.map(f32::to_bits)
            && self.line_height.map(f32::to_bits) == other.line_height.map(f32::to_bits)
    }
}
impl Eq for TextSpan {}
impl std::hash::Hash for TextSpan {
    fn hash<H: std::hash::Hasher>(&self, h: &mut H) {
        self.text.hash(h);
        self.color.hash(h);
        self.weight.hash(h);
        self.font_family.hash(h);
        self.font_style.hash(h);
        self.font_size.map(f32::to_bits).hash(h);
        self.line_height.map(f32::to_bits).hash(h);
    }
}
