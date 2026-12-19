use crate::{Color, ImageStyle, Rect, ShapePaint, TextStyle, Transform2D, UiImage};

/// One renderer-independent drawing operation in back-to-front order.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq)]
pub enum DisplayCommand {
    /// Begin isolated group painting at the requested opacity.
    BeginOpacity {
        /// Group alpha multiplier in `0.0..=1.0`.
        opacity: f32,
    },
    /// Composite the current isolated opacity group.
    EndOpacity,
    /// Draw a rich paragraph composed of styled inline [`TextSpan`](crate::TextSpan) runs.
    RichText {
        /// Destination bounds in local logical pixels.
        bounds: Rect,
        /// Styled inline text runs.
        spans: Vec<crate::TextSpan>,
        /// Base paragraph typography style.
        style: TextStyle,
        /// Accumulated 2D affine transform.
        transform: Transform2D,
        /// Optional axis-aligned clip rectangle in scene coordinates.
        clip: Option<Rect>,
    },
    /// Draw a rectangle or rounded rectangle with optional border and drop shadow.
    Shape {
        /// Shape bounds in local logical pixels.
        bounds: Rect,
        /// Fill, border, corner radii, opacity, and shadow settings.
        paint: ShapePaint,
        /// Accumulated 2D affine transform.
        transform: Transform2D,
        /// Optional axis-aligned clip rectangle in scene coordinates.
        clip: Option<Rect>,
    },
    /// Draw a plain text string inside `bounds`.
    Text {
        /// Text layout bounds in local logical pixels.
        bounds: Rect,
        /// Typography style.
        style: TextStyle,
        /// UTF-8 text string.
        text: String,
        /// Accumulated 2D affine transform.
        transform: Transform2D,
        /// Optional axis-aligned clip rectangle in scene coordinates.
        clip: Option<Rect>,
    },
    /// Draw an image or rasterized SVG icon inside `bounds`.
    Image {
        /// Destination bounds in local logical pixels.
        bounds: Rect,
        /// Image bitmap or scalable icon descriptor.
        image: UiImage,
        /// Scaling, opacity, and corner radius settings.
        style: ImageStyle,
        /// Accumulated 2D affine transform.
        transform: Transform2D,
        /// Optional axis-aligned clip rectangle in scene coordinates.
        clip: Option<Rect>,
    },
}

/// An immutable, ordered paint description produced by a UI scene.
#[derive(Clone, Debug, PartialEq)]
pub struct DisplayList {
    /// Monotonically increasing revision number for this list.
    pub revision: u64,
    /// Background clear color applied before commands execute.
    pub clear_color: Color,
    /// Ordered drawing commands in back-to-front paint order.
    pub commands: Vec<DisplayCommand>,
}

impl DisplayList {
    /// Create an empty display list with the given `revision` and `clear_color`.
    pub fn new(revision: u64, clear_color: Color) -> Self {
        Self {
            revision,
            clear_color,
            commands: Vec::new(),
        }
    }
}

impl Default for DisplayList {
    fn default() -> Self {
        Self::new(0, Color::BACKGROUND)
    }
}

/// Errors returned when finishing an unbalanced [`DisplayListBuilder`].
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DisplayListBuildError {
    /// `push_transform` and `pop_transform` calls were not balanced.
    UnbalancedTransforms,
    /// `push_clip` and `pop_clip` calls were not balanced.
    UnbalancedClips,
}

impl std::fmt::Display for DisplayListBuildError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnbalancedTransforms => {
                write!(f, "display list builder has unbalanced transform pushes")
            }
            Self::UnbalancedClips => write!(f, "display list builder has unbalanced clip pushes"),
        }
    }
}

impl std::error::Error for DisplayListBuildError {}

#[derive(Clone, Copy, Debug, PartialEq)]
enum ClipState {
    Unbounded,
    Bounded(Rect),
    Empty,
}

/// A small stateful builder. Push/pop operations are explicit so clipping and
/// transforms stay local to the intended group of commands.
#[derive(Clone, Debug)]
pub struct DisplayListBuilder {
    list: DisplayList,
    transforms: Vec<Transform2D>,
    clips: Vec<ClipState>,
}

impl DisplayListBuilder {
    /// Create a new builder initialized with an identity transform and unbounded clip.
    pub fn new(revision: u64, clear_color: Color) -> Self {
        Self {
            list: DisplayList::new(revision, clear_color),
            transforms: vec![Transform2D::IDENTITY],
            clips: vec![ClipState::Unbounded],
        }
    }

    /// Push a `local` transform composed onto the current transform stack.
    pub fn push_transform(&mut self, local: Transform2D) {
        let current = *self.transforms.last().expect("root transform exists");
        self.transforms.push(current.compose(local));
    }

    /// Pop the most recent pushed transform, returning an error if unbalanced.
    pub fn pop_transform(&mut self) -> Result<(), DisplayListBuildError> {
        if self.transforms.len() == 1 {
            return Err(DisplayListBuildError::UnbalancedTransforms);
        }
        self.transforms.pop();
        Ok(())
    }

    /// Add a rectangular clip in the current local coordinate system.
    /// Rotated clips are conservatively represented by their axis-aligned bounds.
    pub fn push_clip(&mut self, bounds: Rect) {
        let current = *self.transforms.last().expect("root transform exists");
        let transformed = current.transform_rect_bounds(bounds);
        let parent = *self.clips.last().expect("root clip exists");
        let next = match parent {
            ClipState::Unbounded if transformed.is_finite_positive() => {
                ClipState::Bounded(transformed)
            }
            ClipState::Unbounded => ClipState::Empty,
            ClipState::Bounded(parent) => parent
                .intersection(transformed)
                .map(ClipState::Bounded)
                .unwrap_or(ClipState::Empty),
            ClipState::Empty => ClipState::Empty,
        };
        self.clips.push(next);
    }

    /// Pop the most recent clip rectangle, returning an error if unbalanced.
    pub fn pop_clip(&mut self) -> Result<(), DisplayListBuildError> {
        if self.clips.len() == 1 {
            return Err(DisplayListBuildError::UnbalancedClips);
        }
        self.clips.pop();
        Ok(())
    }

    /// Append a solid-filled axis-aligned rectangle command.
    pub fn fill_rect(&mut self, bounds: Rect, color: Color) {
        self.shape(bounds, ShapePaint::fill(color));
    }

    /// Append a shape command using the current transform and clip.
    pub fn shape(&mut self, bounds: Rect, paint: ShapePaint) {
        self.push_command(|transform, clip| DisplayCommand::Shape {
            bounds,
            paint,
            transform,
            clip,
        });
    }

    /// Append a plain text command using the current transform and clip.
    pub fn text(&mut self, bounds: Rect, text: String, style: TextStyle) {
        self.push_command(|transform, clip| DisplayCommand::Text {
            bounds,
            style,
            text,
            transform,
            clip,
        });
    }

    /// Append an image command using the current transform and clip.
    pub fn image(&mut self, bounds: Rect, image: UiImage, style: ImageStyle) {
        self.push_command(|transform, clip| DisplayCommand::Image {
            bounds,
            image,
            style,
            transform,
            clip,
        });
    }

    fn push_command(&mut self, make: impl FnOnce(Transform2D, Option<Rect>) -> DisplayCommand) {
        let Some(clip) = self.clips.last() else {
            unreachable!("root clip exists")
        };
        if *clip == ClipState::Empty {
            return;
        }
        let transform = *self.transforms.last().expect("root transform exists");
        let clip = match clip {
            ClipState::Unbounded => None,
            ClipState::Bounded(bounds) => Some(*bounds),
            ClipState::Empty => unreachable!("empty clips return above"),
        };
        self.list.commands.push(make(transform, clip));
    }

    /// Finish building and return the [`DisplayList`], validating balanced scopes.
    pub fn finish(self) -> Result<DisplayList, DisplayListBuildError> {
        if self.transforms.len() != 1 {
            return Err(DisplayListBuildError::UnbalancedTransforms);
        }
        if self.clips.len() != 1 {
            return Err(DisplayListBuildError::UnbalancedClips);
        }
        Ok(self.list)
    }
}

/// Compatibility alias for [`DisplayCommand`].
pub type RenderCommand = DisplayCommand;
/// Compatibility alias for [`DisplayList`].
pub type RenderList = DisplayList;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::CornerRadii;

    #[test]
    fn commands_remain_in_insertion_order_and_keep_full_styles() {
        let mut builder = DisplayListBuilder::new(3, Color::BACKGROUND);
        builder.image(
            Rect::new(0.0, 0.0, 4.0, 4.0),
            UiImage::from_rgba(1, 1, vec![255; 4]).unwrap(),
            ImageStyle::default(),
        );
        builder.shape(
            Rect::new(0.0, 0.0, 2.0, 2.0),
            ShapePaint {
                radii: CornerRadii::uniform(5.0),
                ..ShapePaint::fill(Color::ACCENT)
            },
        );
        let list = builder.finish().unwrap();
        assert!(matches!(list.commands[0], DisplayCommand::Image { .. }));
        assert!(matches!(list.commands[1], DisplayCommand::Shape { .. }));
        let DisplayCommand::Shape { paint, .. } = &list.commands[1] else {
            unreachable!()
        };
        assert_eq!(paint.radii, CornerRadii::uniform(5.0));
    }

    #[test]
    fn nested_transforms_and_clips_are_captured_per_command() {
        let mut builder = DisplayListBuilder::new(7, Color::BACKGROUND);
        builder.push_transform(Transform2D::translation(10.0, 5.0));
        builder.push_clip(Rect::new(0.0, 0.0, 20.0, 20.0));
        builder.push_clip(Rect::new(5.0, 4.0, 20.0, 8.0));
        builder.fill_rect(Rect::new(0.0, 0.0, 4.0, 4.0), Color::ACCENT);
        builder.pop_clip().unwrap();
        builder.fill_rect(Rect::new(0.0, 0.0, 4.0, 4.0), Color::TEXT);
        builder.pop_clip().unwrap();
        builder.pop_transform().unwrap();
        let list = builder.finish().unwrap();

        let DisplayCommand::Shape {
            transform, clip, ..
        } = &list.commands[0]
        else {
            unreachable!()
        };
        assert_eq!(*transform, Transform2D::translation(10.0, 5.0));
        assert_eq!(*clip, Some(Rect::new(15.0, 9.0, 15.0, 8.0)));
        let DisplayCommand::Shape { clip, .. } = &list.commands[1] else {
            unreachable!()
        };
        assert_eq!(*clip, Some(Rect::new(10.0, 5.0, 20.0, 20.0)));
    }

    #[test]
    fn disjoint_clip_suppresses_commands_and_unbalanced_scopes_are_errors() {
        let mut builder = DisplayListBuilder::new(0, Color::BACKGROUND);
        builder.push_clip(Rect::new(0.0, 0.0, 2.0, 2.0));
        builder.push_clip(Rect::new(4.0, 4.0, 2.0, 2.0));
        builder.fill_rect(Rect::new(0.0, 0.0, 10.0, 10.0), Color::ACCENT);
        assert!(builder.pop_clip().is_ok());
        assert!(builder.pop_clip().is_ok());
        assert!(builder.finish().unwrap().commands.is_empty());

        let mut unbalanced = DisplayListBuilder::new(0, Color::BACKGROUND);
        unbalanced.push_transform(Transform2D::scale(2.0, 2.0));
        assert_eq!(
            unbalanced.finish(),
            Err(DisplayListBuildError::UnbalancedTransforms)
        );
    }
}
