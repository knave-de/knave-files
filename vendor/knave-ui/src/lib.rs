#![warn(missing_docs)]
//! Renderer-independent UI primitives, CSS-styled widgets, and retained scene layout.
//!
//! `knave-ui` owns logical geometry ([`Rect`], [`Transform2D`]), paint styles
//! ([`Color`], [`ShapePaint`], [`TextStyle`]), ordered [`DisplayList`]s, and
//! the retained [`toolkit::Scene`] interaction model with no GPU, Wayland, or
//! desktop-service dependencies.
//!
//! Guides, widget references, and the CSS specification live on the
//! [Knave UI documentation site](https://knave-de.github.io/ui/overview/)
//! ([Widgets](https://knave-de.github.io/ui/widgets/) ·
//! [CSS Reference](https://knave-de.github.io/css/overview/)).
//! Pair this crate with [`knave-renderer`](https://docs.rs/knave-renderer) for
//! `wgpu` rendering and [`knave-app`](https://docs.rs/knave-app) for standalone
//! application window hosting.
//!
//! ```
//! use knave_ui::toolkit::{
//!     Element, Layout, Length, Scene, TextLayout, TextMeasurer, Widget,
//! };
//! use knave_ui::{DisplayCommand, TextSpan, TextStyle};
//!
//! struct StubText;
//! impl TextMeasurer for StubText {
//!     fn measure(&mut self, text: &str, style: &TextStyle, _: f32) -> TextLayout {
//!         TextLayout {
//!             size: [text.len() as f32 * 8.0, style.line_height],
//!             ..Default::default()
//!         }
//!     }
//!     fn measure_spans(&mut self, spans: &[TextSpan], style: &TextStyle, _: f32) -> TextLayout {
//!         let len: usize = spans.iter().map(|s| s.text.len()).sum();
//!         TextLayout {
//!             size: [len as f32 * 8.0, style.line_height],
//!             ..Default::default()
//!         }
//!     }
//! }
//!
//! let root = Element::new(1, Widget::Panel)
//!     .layout(Layout::new().padding(16.0))
//!     .children(vec![Element::new(2, Widget::Button("Click me".into()))]);
//! let mut scene = Scene::new(root)?;
//! let list = scene.display_list([320.0, 200.0], &mut StubText);
//! assert!(list.commands.iter().any(|c| matches!(c, DisplayCommand::Shape { .. })));
//! # Ok::<(), knave_ui::toolkit::UiError>(())
//! ```

mod display_list;
mod geometry;
mod paint;
pub mod toolkit;

use std::sync::Arc;

pub use display_list::{
    DisplayCommand, DisplayList, DisplayListBuildError, DisplayListBuilder, RenderCommand,
    RenderList,
};
pub use geometry::{Rect, Transform2D};
pub use paint::{
    Border, BoxShadow, Color, CornerRadii, EdgeBorders, FontStyle, HeadingLevel, ImageFit,
    ImageStyle, ShapePaint, TextAlign, TextSpan, TextStyle, TextWrap,
};

/// Fonts shipped with Knave UI and loaded by `knave-renderer` by default.
/// Applications can still request another family through `TextStyle` or CSS.
pub mod fonts {
    /// Bundled `Poppins` regular TTF font bytes (`sans-serif`, `OFL-1.1`).
    pub const POPPINS_REGULAR: &[u8] = include_bytes!("../assets/fonts/Poppins-Regular.ttf");
    /// Bundled `Poppins` bold TTF font bytes (`sans-serif`, `OFL-1.1`).
    pub const POPPINS_BOLD: &[u8] = include_bytes!("../assets/fonts/Poppins-Bold.ttf");
    /// Bundled `Noto Serif` TTF font bytes (`serif`, `OFL-1.1`).
    pub const NOTO_SERIF: &[u8] = include_bytes!("../assets/fonts/NotoSerif.ttf");
    /// Bundled `JetBrains Mono` TTF font bytes (`monospace`, `OFL-1.1`).
    pub const JETBRAINS_MONO: &[u8] = include_bytes!("../assets/fonts/JetBrainsMono.ttf");
}

/// Immutable straight-alpha RGBA8 image or scalable themed icon bitmap.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UiImage {
    width: u32,
    height: u32,
    pixels: Arc<[u8]>,
    tabler: Option<(toolkit::TablerIcon, Color)>,
}

const MAX_SVG_BYTES: usize = 64 * 1024;
const MAX_SVG_RASTER_DIM: u32 = 512;

impl UiImage {
    /// Create an image from straight-alpha RGBA8 pixel bytes (`4 * width * height`).
    ///
    /// Returns `None` if `width == 0`, `height == 0`, the byte count overflows,
    /// or `pixels.len()` does not match `width * height * 4`.
    pub fn from_rgba(width: u32, height: u32, pixels: Vec<u8>) -> Option<Self> {
        let expected = (width as usize)
            .checked_mul(height as usize)?
            .checked_mul(4)?;
        if pixels.len() != expected || width == 0 || height == 0 {
            return None;
        }
        Some(Self {
            width,
            height,
            pixels: Arc::from(pixels.into_boxed_slice()),
            tabler: None,
        })
    }

    /// Rasterize an application-supplied SVG document into a straight-alpha [`UiImage`].
    ///
    /// Rejects empty or oversized (> 64 KiB) SVG documents, invalid markup, and
    /// target dimensions outside `1..=512`.
    pub fn from_svg(svg: &str, width: u32, height: u32) -> Option<Self> {
        if svg.is_empty()
            || svg.len() > MAX_SVG_BYTES
            || !(1..=MAX_SVG_RASTER_DIM).contains(&width)
            || !(1..=MAX_SVG_RASTER_DIM).contains(&height)
        {
            return None;
        }
        let tree = resvg::usvg::Tree::from_str(svg, &resvg::usvg::Options::default()).ok()?;
        let tree_size = tree.size();
        if tree_size.width() <= 0.0 || tree_size.height() <= 0.0 {
            return None;
        }
        let mut pixmap = resvg::tiny_skia::Pixmap::new(width, height)?;
        resvg::render(
            &tree,
            resvg::tiny_skia::Transform::from_scale(
                width as f32 / tree_size.width(),
                height as f32 / tree_size.height(),
            ),
            &mut pixmap.as_mut(),
        );
        // tiny-skia renders premultiplied RGBA8; UiImage stores straight-alpha RGBA8.
        let pixels = pixmap
            .data()
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|&[r, g, b, a]| {
                if a == 0 {
                    [0, 0, 0, 0]
                } else if a == u8::MAX {
                    [r, g, b, a]
                } else {
                    let alpha = u16::from(a);
                    let half = alpha / 2;
                    let unpremul = |c: u8| ((u16::from(c) * 255 + half) / alpha).min(255) as u8;
                    [unpremul(r), unpremul(g), unpremul(b), a]
                }
            })
            .collect();
        Self::from_rgba(width, height, pixels)
    }

    /// Return the image width in pixels.
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Return the image height in pixels.
    pub fn height(&self) -> u32 {
        self.height
    }

    /// Return the straight-alpha RGBA8 pixel buffer (`width * height * 4` bytes).
    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    /// Rerasterize a scalable icon at its device-pixel dimensions.
    /// Bitmap images return `None` and retain their original sampling behavior.
    pub fn rasterize_icon(&self, width: u32, height: u32) -> Option<Self> {
        let (icon, color) = self.tabler?;
        icon.raster(color, width, height)
    }

    /// Return a stable identity key derived from the backing pixel allocation.
    pub fn cache_key(&self) -> usize {
        Arc::as_ptr(&self.pixels) as *const u8 as usize
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn from_svg_renders_straight_alpha_and_rejects_invalid_inputs() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><rect x="0" y="0" width="10" height="10" fill="#ff0000" fill-opacity="0.5"/></svg>"##;
        let image = UiImage::from_svg(svg, 8, 8).expect("valid svg renders");
        assert_eq!((image.width(), image.height()), (8, 8));
        let first = &image.pixels()[0..4];
        // Unpremultiplied straight alpha keeps the red channel near 255 even at ~50% alpha.
        assert!(
            first[0] >= 250,
            "expected unpremultiplied red, got {first:?}"
        );
        assert_eq!(first[1], 0);
        assert_eq!(first[2], 0);
        assert!(
            (120..=135).contains(&first[3]),
            "expected ~50% alpha, got {first:?}"
        );

        assert!(UiImage::from_svg("", 8, 8).is_none());
        assert!(UiImage::from_svg("<not-svg", 8, 8).is_none());
        assert!(UiImage::from_svg(svg, 0, 8).is_none());
        assert!(UiImage::from_svg(svg, 513, 8).is_none());
        let oversized = format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\">{}</svg>",
            " ".repeat(MAX_SVG_BYTES)
        );
        assert!(UiImage::from_svg(&oversized, 8, 8).is_none());
    }
}
