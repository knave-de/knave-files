use crate::{Color, ImageStyle, ShapePaint, TextStyle, UiImage};

/// Maximum number of elements allowed in one [`Scene`](super::Scene).
pub const MAX_ELEMENTS: usize = 2048;
/// Maximum retained element tree depth and opacity-group nesting depth.
pub const MAX_DEPTH: usize = 48;
/// Maximum byte length for a single text value or paragraph payload (`16 KiB`).
pub const MAX_TEXT_BYTES: usize = 16 * 1024;
/// Maximum number of items in a popup menu, dropdown, or command palette (`1024`).
pub const MAX_MENU_ITEMS: usize = 1024;
/// Upper bound for payload IDs accepted by one drop target.
pub const MAX_DROP_PAYLOADS: usize = 1024;
/// Upper bound for caller supplied layout dimensions, in logical pixels.
/// This keeps layout arithmetic finite and bounds renderer inputs.
pub const MAX_LAYOUT_METRIC: f32 = 1_000_000.0;

/// Unique caller-assigned identifier for a retained [`Element`] in a [`Scene`](super::Scene).
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct ElementId(
    /// Raw numeric identifier.
    pub u64,
);

/// Sizing policy along one layout axis.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Length {
    /// Fixed size in logical pixels.
    Px(f32),
    /// Fraction (`0.0..=100.0`) of the available parent dimension.
    Percent(f32),
    /// Expand to fill remaining parent space along this axis.
    #[default]
    Fill,
    /// Size automatically from measured intrinsic content and children.
    Auto,
}
/// Child arrangement mode inside a container element.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Flow {
    /// Arrange children horizontally left-to-right.
    Row,
    /// Arrange children vertically top-to-bottom.
    #[default]
    Column,
    /// Arrange children in a fixed-column grid wrapping across rows.
    Grid {
        /// Number of columns in the grid (`1..=MAX_ELEMENTS`).
        columns: usize,
    },
    /// Stack children on top of each other within the same bounds.
    Overlay,
}
/// Cross-axis alignment of children inside a container.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Align {
    /// Align to the leading cross-axis edge.
    #[default]
    Start,
    /// Center along the cross axis.
    Center,
    /// Align to the trailing cross-axis edge.
    End,
    /// Stretch children to fill the cross-axis dimension.
    Stretch,
}

/// Main-axis distribution of children in [`Flow::Row`] and [`Flow::Column`]
/// containers when children do not consume all available space with [`Length::Fill`].
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Justify {
    /// Pack children toward the start of the main axis.
    #[default]
    Start,
    /// Center children along the main axis.
    Center,
    /// Pack children toward the end of the main axis.
    End,
    /// Distribute remaining space evenly between adjacent children.
    SpaceBetween,
}

/// Four-sided spacing or border-width box in logical pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Insets {
    /// Top inset in logical pixels.
    pub top: f32,
    /// Right inset in logical pixels.
    pub right: f32,
    /// Bottom inset in logical pixels.
    pub bottom: f32,
    /// Left inset in logical pixels.
    pub left: f32,
}
impl Insets {
    /// Construct uniform insets with `value` on all four sides.
    pub const fn all(value: f32) -> Self {
        Self {
            top: value,
            right: value,
            bottom: value,
            left: value,
        }
    }
    /// Construct symmetric `vertical` (`top`/`bottom`) and `horizontal` (`left`/`right`) insets.
    pub const fn symmetric(vertical: f32, horizontal: f32) -> Self {
        Self {
            top: vertical,
            right: horizontal,
            bottom: vertical,
            left: horizontal,
        }
    }
    pub(super) fn horizontal(self) -> f32 {
        self.left + self.right
    }
    pub(super) fn vertical(self) -> f32 {
        self.top + self.bottom
    }
    pub(super) fn apply(self, r: crate::Rect) -> crate::Rect {
        crate::Rect::new(
            r.x + self.left,
            r.y + self.top,
            (r.width - self.horizontal()).max(0.0),
            (r.height - self.vertical()).max(0.0),
        )
    }
    pub(super) fn valid(self) -> bool {
        [self.top, self.right, self.bottom, self.left]
            .iter()
            .all(|v| v.is_finite() && (0.0..=MAX_LAYOUT_METRIC).contains(v))
    }
}
/// Controls child overflow. Scroll containers always clip to their content area.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum ClipMode {
    /// Clip children to the container's padded content rectangle.
    #[default]
    Content,
    /// Clip children to the container's outer border box.
    Bounds,
    /// Allow children to paint beyond this container's bounds (ancestors may still clip).
    Visible,
}

/// Layout sizing, box spacing, flow, and alignment parameters for an [`Element`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    /// Horizontal sizing rule.
    pub width: Length,
    /// Vertical sizing rule.
    pub height: Length,
    /// Optional minimum width in logical pixels.
    pub min_width: Option<f32>,
    /// Optional maximum width in logical pixels.
    pub max_width: Option<f32>,
    /// Optional minimum height in logical pixels.
    pub min_height: Option<f32>,
    /// Optional maximum height in logical pixels.
    pub max_height: Option<f32>,
    /// Container child flow mode.
    pub flow: Flow,
    /// Uniform inner padding in logical pixels (ignored when `padding_edges` is `Some`).
    pub padding: f32,
    /// Overrides uniform padding when present.
    pub padding_edges: Option<Insets>,
    /// Layout space reserved for the element border.
    pub border_edges: Insets,
    /// Non-collapsing outer margin in logical pixels.
    pub margin: Insets,
    /// Child clipping policy.
    pub clip: ClipMode,
    /// Space between adjacent children in logical pixels.
    pub gap: f32,
    /// Cross-axis child alignment.
    pub align: Align,
    /// Main-axis child distribution.
    pub justify: Justify,
    /// Visual/hit offset `[dx, dy]` applied after layout in logical pixels.
    pub offset: [f32; 2],
}
impl Default for Layout {
    fn default() -> Self {
        Self {
            width: Length::Fill,
            height: Length::Auto,
            min_width: None,
            max_width: None,
            min_height: None,
            max_height: None,
            flow: Flow::Column,
            padding: 0.0,
            padding_edges: None,
            border_edges: Insets::default(),
            margin: Insets::default(),
            clip: ClipMode::Content,
            gap: 8.0,
            align: Align::Stretch,
            justify: Justify::Start,
            offset: [0.0; 2],
        }
    }
}

impl Layout {
    /// Construct a default layout ready for fluent builder customization.
    pub fn new() -> Self {
        Self::default()
    }
    /// Set the horizontal sizing [`Length`].
    pub fn width(mut self, width: Length) -> Self {
        self.width = width;
        self
    }
    /// Set the vertical sizing [`Length`].
    pub fn height(mut self, height: Length) -> Self {
        self.height = height;
        self
    }
    /// Set the minimum width constraint in logical pixels.
    pub fn min_width(mut self, min_width: f32) -> Self {
        self.min_width = Some(min_width);
        self
    }
    /// Set the maximum width constraint in logical pixels.
    pub fn max_width(mut self, max_width: f32) -> Self {
        self.max_width = Some(max_width);
        self
    }
    /// Set the minimum height constraint in logical pixels.
    pub fn min_height(mut self, min_height: f32) -> Self {
        self.min_height = Some(min_height);
        self
    }
    /// Set the maximum height constraint in logical pixels.
    pub fn max_height(mut self, max_height: f32) -> Self {
        self.max_height = Some(max_height);
        self
    }
    /// Set how children are arranged (`Row`, `Column`, `Grid`, or `Overlay`).
    pub fn flow(mut self, flow: Flow) -> Self {
        self.flow = flow;
        self
    }
    /// Set uniform inner padding in logical pixels and clear per-edge overrides.
    pub fn padding(mut self, padding: f32) -> Self {
        self.padding = padding;
        self.padding_edges = None;
        self
    }
    /// Set the child [`ClipMode`].
    pub fn clip(mut self, clip: ClipMode) -> Self {
        self.clip = clip;
        self
    }
    /// Set spacing between children in logical pixels.
    pub fn gap(mut self, gap: f32) -> Self {
        self.gap = gap;
        self
    }
    /// Set cross-axis [`Align`]ment for children.
    pub fn align(mut self, align: Align) -> Self {
        self.align = align;
        self
    }
    /// Set main-axis [`Justify`] distribution for children.
    pub fn justify(mut self, justify: Justify) -> Self {
        self.justify = justify;
        self
    }
    /// Set a post-layout translation offset `[dx, dy]` in logical pixels.
    pub fn offset(mut self, offset: [f32; 2]) -> Self {
        self.offset = offset;
        self
    }
    /// Set independent per-edge padding [`Insets`].
    pub fn with_padding(mut self, padding: Insets) -> Self {
        self.padding_edges = Some(padding);
        self
    }
    /// Set outer margin [`Insets`] in logical pixels.
    pub fn with_margin(mut self, margin: Insets) -> Self {
        self.margin = margin;
        self
    }
    /// Return combined border + padding insets used to derive the content box.
    pub fn insets(self) -> Insets {
        let p = self.padding_edges.unwrap_or(Insets::all(self.padding));
        Insets {
            top: p.top + self.border_edges.top,
            right: p.right + self.border_edges.right,
            bottom: p.bottom + self.border_edges.bottom,
            left: p.left + self.border_edges.left,
        }
    }
}

/// Inline visual styling properties on an [`Element`], layered underneath CSS overrides.
#[derive(Clone, Debug, PartialEq)]
pub struct Style {
    /// Opacity applied to this element and its descendants as one painted group.
    pub opacity: f32,
    /// Optional explicit background shape paint (preserved when CSS does not override it).
    pub background: Option<ShapePaint>,
    /// Typography settings inherited by CSS and text rendering.
    pub text: TextStyle,
    /// Fallback background color for hovered interactive controls.
    pub hover: Color,
    /// Fallback background color for pressed interactive controls.
    pub pressed: Color,
    /// Fallback background color for selected interactive controls.
    pub selected: Color,
    /// Fallback focus ring color.
    pub focus: Color,
    /// Uniform corner radius fallback in logical pixels.
    pub radius: f32,
    /// Optional per-corner radii overriding [`Style::radius`].
    pub radii: Option<crate::CornerRadii>,
}
impl Default for Style {
    fn default() -> Self {
        Self {
            opacity: 1.0,
            background: None,
            text: TextStyle::default(),
            hover: Color::rgba(49, 64, 83, 255),
            pressed: Color::rgba(28, 40, 58, 255),
            selected: Color::rgba(42, 88, 112, 255),
            focus: Color::ACCENT,
            radius: 6.0,
            radii: None,
        }
    }
}

#[cfg(test)]
mod layout_metric_tests {
    use super::*;

    #[test]
    fn inset_metrics_are_bounded_before_layout_arithmetic() {
        assert!(Insets::all(MAX_LAYOUT_METRIC).valid());
        assert!(!Insets::all(MAX_LAYOUT_METRIC + 1.0).valid());
        let paired = Insets::symmetric(MAX_LAYOUT_METRIC, MAX_LAYOUT_METRIC);
        assert!(paired.valid());
        assert!(paired.horizontal().is_finite());
        assert!(paired.vertical().is_finite());
    }
}

/// Entry inside a popup menu, dropdown, context menu, or combo box.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq)]
pub enum MenuItem {
    /// Selectable action or choice row.
    Option {
        /// Stable caller-assigned option ID emitted by [`Action::Selected`](super::Action::Selected).
        id: u64,
        /// Visible option label.
        label: String,
        /// Whether the row can be highlighted and selected.
        enabled: bool,
    },
    /// Non-interactive horizontal divider line.
    Separator,
}
impl MenuItem {
    /// Construct an enabled [`MenuItem::Option`].
    pub fn option(id: u64, label: impl Into<String>) -> Self {
        Self::Option {
            id,
            label: label.into(),
            enabled: true,
        }
    }
    /// Return `true` when this item is an enabled option rather than a disabled item or separator.
    pub fn selectable(&self) -> bool {
        matches!(self, Self::Option { enabled: true, .. })
    }
}

/// Axis orientation for sliders and splitters.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Orientation {
    /// Left-to-right horizontal axis.
    #[default]
    Horizontal,
    /// Top-to-bottom vertical axis.
    Vertical,
}

/// Pixels of wheel/trackpad delta per keyboard-sized increment. Disabled by default.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SliderScroll {
    /// Scroll wheel distance in logical pixels needed to advance one step.
    pub pixels_per_step: f64,
    /// Reverse scroll increment direction when `true`.
    pub inverted: bool,
}
impl Default for SliderScroll {
    fn default() -> Self {
        Self {
            pixels_per_step: 40.0,
            inverted: false,
        }
    }
}

/// Bounded numeric slider state shared by [`Widget::Slider`] and [`Widget::Splitter`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slider {
    min: f64,
    max: f64,
    value: f64,
    step: Option<f64>,
    scroll: Option<SliderScroll>,
    scroll_remainder: f64,
    /// Axis orientation (`Horizontal` or `Vertical`).
    pub orientation: Orientation,
}
impl Slider {
    /// Construct a slider within `[min, max]`, clamped to `value` and optional discrete `step`.
    pub fn new(min: f64, max: f64, value: f64, step: Option<f64>) -> Result<Self, UiError> {
        if !min.is_finite()
            || !max.is_finite()
            || !(max - min).is_finite()
            || max <= min
            || !value.is_finite()
            || step.is_some_and(|s| !s.is_finite() || s <= 0.0)
        {
            return Err(UiError::InvalidRange);
        }
        let mut result = Self {
            min,
            max,
            value: min,
            step,
            scroll: None,
            scroll_remainder: 0.0,
            orientation: Orientation::Horizontal,
        };
        result.set(value);
        Ok(result)
    }
    /// Configure optional mouse-wheel/trackpad adjustment behavior.
    pub fn with_scroll(mut self, options: Option<SliderScroll>) -> Result<Self, UiError> {
        if options.is_some_and(|o| !o.pixels_per_step.is_finite() || o.pixels_per_step <= 0.0) {
            return Err(UiError::InvalidRange);
        }
        self.scroll = options;
        self.scroll_remainder = 0.0;
        Ok(self)
    }
    pub(super) fn scroll_by(&mut self, delta: f32) -> Option<bool> {
        let options = self.scroll?;
        let direction = if options.inverted { 1.0 } else { -1.0 };
        let units = (f64::from(delta) * direction / options.pixels_per_step).clamp(-1e6, 1e6);
        if self.step.is_some() {
            if self.scroll_remainder.signum() != units.signum() {
                self.scroll_remainder = 0.0;
            }
            self.scroll_remainder += units;
            let whole = self.scroll_remainder.trunc();
            self.scroll_remainder -= whole;
            Some(self.increment(whole))
        } else {
            Some(self.increment(units))
        }
    }
    /// Return the current numeric value.
    pub fn value(&self) -> f64 {
        self.value
    }
    /// Return the current normalized position in `0.0..=1.0`.
    pub fn fraction(&self) -> f32 {
        ((self.value - self.min) / (self.max - self.min)) as f32
    }
    /// Clamp and snap `value` to any configured step, returning `true` if the value changed.
    pub fn set(&mut self, value: f64) -> bool {
        if !value.is_finite() {
            return false;
        }
        let mut next = value.clamp(self.min, self.max);
        if next != self.max
            && next != self.min
            && let Some(step) = self.step
        {
            let units = (next - self.min) / step;
            if units.is_finite() {
                next = (self.min + units.round() * step).clamp(self.min, self.max);
            }
        }
        let changed = next != self.value;
        self.value = next;
        changed
    }
    /// Update the slider from a normalized fraction in `0.0..=1.0`.
    pub fn set_fraction(&mut self, fraction: f32) -> bool {
        self.set(self.min + f64::from(fraction.clamp(0.0, 1.0)) * (self.max - self.min))
    }
    /// Adjust the value by `direction` steps (or 1% of the range when continuous).
    pub fn increment(&mut self, direction: f64) -> bool {
        self.set(self.value + direction * self.step.unwrap_or((self.max - self.min) / 100.0))
    }
}

/// Core widget variant rendered and driven by a retained [`Element`].
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq)]
pub enum Widget {
    /// Generic layout and surface container (`panel`, `row`, `column`, `grid`, `overlay`).
    Panel,
    /// Application-supplied icon with accessible name (`icon`).
    Icon(super::Icon),
    /// Bundled scalable Tabler vector icon (`icon`).
    TablerIcon(super::TablerIcon),
    /// Frozen display-list preview captured via [`SceneSnapshot`](super::SceneSnapshot) (`scene-snapshot`).
    SceneSnapshot(super::SceneSnapshot),
    /// Page indicator and prev/next control (`pagination`).
    Pagination {
        /// Zero-based active page index.
        page: usize,
        /// Total page count.
        pages: usize,
    },
    /// Solid color swatch display (`color-swatch`).
    ColorSwatch(Color),
    /// Virtualized-paint list, icon grid, tree, or sortable table (`collection`).
    Collection(super::Collection),
    /// Determinate (`Some(0.0..=1.0)`) or indeterminate (`None`) progress bar (`progress`).
    Progress {
        /// Normalized completion fraction or `None` for indeterminate progress.
        value: Option<f64>,
    },
    /// Animated busy indicator (`spinner`).
    Spinner,
    /// Temporary status notification banner (`toast`).
    Toast {
        /// Visible toast message text.
        label: String,
        /// Auto-dismiss duration while active and unpaused.
        lifetime: std::time::Duration,
    },
    /// Plain text label or inline paragraph span (`text`).
    Text(String),
    /// Rich paragraph combining inline [`TextSpan`](crate::TextSpan)s and child spans (`paragraph`).
    Paragraph(Vec<crate::TextSpan>),
    /// Bitmap or rasterized SVG image (`image`).
    Image(UiImage, ImageStyle),
    /// Clickable push button (`button`).
    Button(String),
    /// Interactive hyperlink emitting [`Action::OpenLink`](super::Action::OpenLink) (`link`).
    Link {
        /// Visible link text.
        label: String,
        /// Target identifier or URL string.
        target: String,
    },
    /// Tri-state checkbox (`mixed-checkbox`).
    MixedCheckbox {
        /// Label displayed beside the indicator.
        label: String,
        /// Current check state (`Unchecked`, `Checked`, or `Mixed`).
        state: super::CheckState,
    },
    /// On/off toggle switch (`toggle` / `switch`).
    Toggle {
        /// Label displayed beside the switch track.
        label: String,
        /// Whether the switch is currently enabled/on.
        checked: bool,
    },
    /// Boolean checkbox (`checkbox`).
    Checkbox {
        /// Label displayed beside the checkbox indicator.
        label: String,
        /// Whether the box is checked.
        checked: bool,
    },
    /// Continuous or stepped numeric slider (`slider`).
    Slider(Slider),
    /// Interactive pane divider inside an [`Element::split_view`] (`splitter`).
    Splitter(Slider),
    /// Collapsible disclosure header controlling a sibling element (`disclosure`).
    Disclosure {
        /// Header label text.
        label: String,
        /// Sibling element ID whose visibility is toggled.
        content: ElementId,
        /// Whether `content` is currently visible.
        expanded: bool,
        /// Optional owning accordion container ID for mutually exclusive expansion.
        accordion: Option<ElementId>,
    },
    /// Editable text, password, multiline, search, or numeric field (`text-input`).
    TextInput(super::TextEdit),
    /// Editable input field paired with filterable popup suggestions (`combo-box`).
    ComboBox {
        /// Active query text editor.
        edit: super::TextEdit,
        /// Full item list filtered on edits.
        items: Vec<MenuItem>,
        /// Currently matching suggestion rows.
        suggestions: Vec<MenuItem>,
    },
    /// Select dropdown button and popup choice menu (`dropdown`).
    Dropdown {
        /// Fallback label displayed when no option is selected.
        label: String,
        /// Available dropdown items.
        items: Vec<MenuItem>,
        /// Currently selected option ID, if any.
        selected: Option<u64>,
    },
    /// Right-click / Shift+F10 / Menu-key context menu trigger (`context-menu`).
    ContextMenu {
        /// Label displayed for the underlying area.
        label: String,
        /// Context menu rows.
        items: Vec<MenuItem>,
    },
    /// Menu button opening a popup action menu (`menu`).
    Menu {
        /// Menu button label.
        label: String,
        /// Menu rows.
        items: Vec<MenuItem>,
    },
    /// Selectable item inside a [`SelectionGroup`](super::SelectionGroup) or list (`selectable`).
    Selectable {
        /// Item label.
        label: String,
        /// Whether this item is currently selected.
        selected: bool,
    },
    /// Pointer-draggable item emitting `DragStarted`/`DragMoved`/`DragFinished` (`draggable`).
    Draggable(String),
    /// Horizontal or vertical visual divider line (`separator`).
    Separator,
    /// Vertically scrollable viewport container (`scroll`).
    Scroll,
    /// Floating overlay container rendered above normal scene layers (`popup` / `dialog`).
    Popup {
        /// Whether opening this popup traps focus and blocks background pointer input.
        modal: bool,
    },
}
impl Widget {
    pub(crate) fn focusable(&self) -> bool {
        matches!(
            self,
            Self::Collection(_)
                | Self::Pagination { .. }
                | Self::Button(_)
                | Self::Link { .. }
                | Self::MixedCheckbox { .. }
                | Self::Toggle { .. }
                | Self::Checkbox { .. }
                | Self::Slider(_)
                | Self::Splitter(_)
                | Self::Disclosure { .. }
                | Self::TextInput(_)
                | Self::ComboBox { .. }
                | Self::Dropdown { .. }
                | Self::Menu { .. }
                | Self::ContextMenu { .. }
                | Self::Selectable { .. }
                | Self::Draggable(_)
        )
    }
    pub(crate) fn label(&self) -> &str {
        match self {
            Self::Text(s) | Self::Button(s) | Self::Draggable(s) => s,
            Self::Icon(icon) => &icon.name,
            Self::Toast { label, .. }
            | Self::Disclosure { label, .. }
            | Self::Link { label, .. }
            | Self::MixedCheckbox { label, .. }
            | Self::Toggle { label, .. }
            | Self::Checkbox { label, .. }
            | Self::Dropdown { label, .. }
            | Self::Menu { label, .. }
            | Self::ContextMenu { label, .. }
            | Self::Selectable { label, .. } => label,
            Self::TextInput(edit) | Self::ComboBox { edit, .. } => edit.text(),
            _ => "",
        }
    }
    pub(crate) fn display_label(&self) -> &str {
        if let Self::Dropdown {
            items, selected, ..
        } = self
        {
            items
                .iter()
                .find_map(|item| match item {
                    MenuItem::Option { id, label, .. } if Some(*id) == *selected => {
                        Some(label.as_str())
                    }
                    _ => None,
                })
                .unwrap_or_else(|| self.label())
        } else {
            self.label()
        }
    }
    pub(crate) fn label_reserve(&self) -> f32 {
        match self {
            Self::Checkbox { .. } | Self::MixedCheckbox { .. } => 26.0,
            Self::Toggle { .. } => 40.0,
            _ => 0.0,
        }
    }
    pub(crate) fn menu(&self) -> Option<&[MenuItem]> {
        match self {
            Self::Dropdown { items, .. }
            | Self::Menu { items, .. }
            | Self::ContextMenu { items, .. } => Some(items),
            Self::ComboBox { suggestions, .. } => Some(suggestions),
            _ => None,
        }
    }
}

/// Application-defined payload moved by pointer drag and drop.
///
/// The scene never interprets the identifier. Applications attach a source to
/// an element, accept the same identifier on one or more targets, and apply
/// their own state change when `Action::Drop` names a target.
#[derive(Clone, Debug, PartialEq)]
pub struct DragSource {
    /// Application-defined opaque payload identifier.
    pub payload: u64,
    /// Short label painted beside the pointer while dragging.
    pub label: String,
    /// Optional preview painted before the label, such as a file icon or thumbnail.
    pub image: Option<crate::UiImage>,
}
impl DragSource {
    /// Create a drag source carrying `payload` and floating ghost `label`.
    pub fn new(payload: u64, label: impl Into<String>) -> Self {
        Self {
            payload,
            label: label.into(),
            image: None,
        }
    }
    /// Paint `image` before the ghost label while dragging.
    pub fn with_image(mut self, image: crate::UiImage) -> Self {
        self.image = Some(image);
        self
    }
}

/// A region that accepts drag payloads. `accept: None` accepts every payload.
#[derive(Clone, Debug, PartialEq)]
pub struct DropTarget {
    /// Allowed payload IDs, or `None` to accept every payload.
    pub accept: Option<Vec<u64>>,
}
impl DropTarget {
    /// Construct a target accepting any payload ID.
    pub fn any() -> Self {
        Self { accept: None }
    }
    /// Construct a target accepting only the deduplicated `payloads` IDs.
    pub fn accepting(payloads: impl IntoIterator<Item = u64>) -> Self {
        let mut accept: Vec<u64> = payloads.into_iter().collect();
        accept.sort_unstable();
        accept.dedup();
        Self {
            accept: Some(accept),
        }
    }
    /// Return `true` if `payload` is accepted by this target.
    pub fn accepts(&self, payload: u64) -> bool {
        self.accept
            .as_ref()
            .is_none_or(|accept| accept.contains(&payload))
    }
}

/// Semantic pointer appearance; the platform host supplies the cursor image.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum CursorShape {
    /// Standard default arrow pointer.
    #[default]
    Default,
    /// Interactive pointing hand cursor.
    Pointer,
    /// Text selection I-beam cursor.
    Text,
    /// Open hand cursor indicating draggable content.
    Grab,
    /// Closed hand cursor during an active drag.
    Grabbing,
    /// Four-way move cursor.
    Move,
    /// Horizontal east-west resize cursor.
    EwResize,
    /// Vertical north-south resize cursor.
    NsResize,
    /// Diagonal northwest-southeast resize cursor.
    NwseResize,
    /// Diagonal northeast-southwest resize cursor.
    NeswResize,
    /// Crosshair cursor.
    Crosshair,
    /// Busy/wait cursor.
    Wait,
    /// Background progress cursor.
    Progress,
    /// Prohibited/disabled target cursor.
    NotAllowed,
    /// Explicitly hidden cursor.
    Hidden,
}

/// Retained node in a [`Scene`](super::Scene) element tree.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq)]
pub struct Element {
    /// Target results collection ID for command-palette query inputs.
    pub command_target: Option<ElementId>,
    /// Backing state when this element is a [`ComponentKind::ColorPicker`](super::ComponentKind::ColorPicker).
    pub color_picker: Option<super::ColorPickerState>,
    /// Channel metadata when this element is a color-picker channel slider.
    pub color_channel: Option<super::ColorChannel>,
    /// Split-view pane parameters when this element is a [`ComponentKind::SplitView`](super::ComponentKind::SplitView).
    pub split_layout: Option<super::SplitLayout>,
    /// Semantic intent variant when this element is a styled button.
    pub button_variant: Option<super::ButtonVariant>,
    /// Semantic identity for composed elements and text roles.
    pub component: Option<super::ComponentKind>,
    /// Semantic metadata exported by [`Scene::accessibility`](super::Scene::accessibility).
    pub semantics: super::Semantics,
    /// Single-selection group mode when this container manages selectable children.
    pub selection_group: Option<super::SelectionGroup>,
    /// Unique element ID within its scene.
    pub id: ElementId,
    /// CSS class names used by the scene stylesheet.
    pub classes: Vec<String>,
    /// CSS style ID, independent of the retained scene ElementId.
    pub style_id: Option<String>,
    /// Core widget data and behavior.
    pub widget: Widget,
    /// Sizing, spacing, and child-flow configuration.
    pub layout: Layout,
    /// Inline visual style fallback layered beneath CSS rules.
    pub style: Style,
    /// Whether this element and its descendants accept input.
    pub enabled: bool,
    /// Whether this element is laid out, painted, and reachable.
    pub visible: bool,
    /// Whether this element paints its own background, border and outline.
    /// Structural host surfaces can disable box painting while retaining layout and content.
    pub paint_surface: bool,
    /// Ordered child elements.
    pub children: Vec<Element>,
    /// Optional hover tooltip text.
    pub tooltip: Option<String>,
    /// Fit a text label to its box with a trailing ellipsis when it overflows.
    pub ellipsize: bool,
    /// None selects the widget default; explicit shapes also apply to its passive children.
    pub cursor: Option<CursorShape>,
    /// Pointer drags from this element start an application drag-and-drop gesture.
    pub drag_source: Option<DragSource>,
    /// The nearest visible, enabled ancestor with a target accepts compatible drops.
    pub drop_target: Option<DropTarget>,
}
impl Element {
    /// Construct a visible, enabled element with numeric `id` and `widget`.
    pub fn new(id: u64, widget: Widget) -> Self {
        let mut style = Style::default();
        if matches!(
            widget,
            Widget::Button(_)
                | Widget::Draggable(_)
                | Widget::Selectable { .. }
                | Widget::Dropdown { .. }
                | Widget::Menu { .. }
        ) {
            style.text.wrap = crate::TextWrap::None;
        }
        Self {
            command_target: None,
            color_picker: None,
            color_channel: None,
            split_layout: None,
            button_variant: None,
            component: None,
            semantics: super::Semantics::default(),
            selection_group: None,
            id: ElementId(id),
            classes: Vec::new(),
            style_id: None,
            widget,
            layout: Layout::default(),
            style,
            enabled: true,
            visible: true,
            paint_surface: true,
            children: Vec::new(),
            tooltip: None,
            ellipsize: false,
            cursor: None,
            drag_source: None,
            drop_target: None,
        }
    }
    /// Create text with the shared H1, H2 or H3 typography and automatic height.
    /// Colors, font family and other style properties can be customized afterward.
    ///
    /// ```
    /// use knave_ui::{HeadingLevel, toolkit::Element};
    /// let title = Element::heading(1, "Preferences", HeadingLevel::H1);
    /// ```
    pub fn heading(id: u64, text: impl Into<String>, level: crate::HeadingLevel) -> Self {
        let mut element = Self::new(id, Widget::Text(text.into()));
        element.style.text = TextStyle::heading(level);
        element.semantics.role = Some(super::Role::Heading);
        element.semantics.heading_level = Some(level);
        element
    }
    /// An inline text element for use as a direct child of a paragraph.
    pub fn span(id: u64, text: impl Into<String>) -> Self {
        Self::new(id, Widget::Text(text.into())).component(super::ComponentKind::Span)
    }
    /// Create text with a subtitle identity that can be styled using `subtitle`.
    pub fn subtitle(id: u64, text: impl Into<String>) -> Self {
        Self::new(id, Widget::Text(text.into())).component(super::ComponentKind::Subtitle)
    }
    /// Create text with a caption identity that can be styled using `caption`.
    pub fn caption(id: u64, text: impl Into<String>) -> Self {
        Self::new(id, Widget::Text(text.into())).component(super::ComponentKind::Caption)
    }
    /// Mark a composed element with a stable semantic CSS identity.
    pub fn component(mut self, component: super::ComponentKind) -> Self {
        self.component = Some(component);
        self
    }
    /// Wrapping for text, paragraphs and control labels. Use Auto height to grow with the text.
    /// Text inputs and popup menu rows remain single-line.
    pub fn text_wrap(mut self, wrap: crate::TextWrap) -> Self {
        self.style.text.wrap = wrap;
        self
    }
    /// Override the resolved [`CursorShape`] when hovering this element or its passive children.
    pub fn cursor(mut self, cursor: CursorShape) -> Self {
        self.cursor = Some(cursor);
        self
    }
    /// Suppress this element's decorative box while preserving its layout, content and children.
    pub fn without_surface(mut self) -> Self {
        self.paint_surface = false;
        self
    }
    /// Begin an application drag-and-drop gesture from this element after the
    /// shared four-logical-pixel threshold. `label` is painted beside the pointer.
    pub fn drag_source(mut self, payload: u64, label: impl Into<String>) -> Self {
        self.drag_source = Some(DragSource::new(payload, label));
        self
    }
    /// Show `image` in the drag ghost. Call after [`Element::drag_source`]; it
    /// does nothing on an element without a drag source.
    pub fn drag_image(mut self, image: crate::UiImage) -> Self {
        if let Some(source) = &mut self.drag_source {
            source.image = Some(image);
        }
        self
    }
    /// Accept every application payload in this element and its passive descendants.
    pub fn drop_target(mut self) -> Self {
        self.drop_target = Some(DropTarget::any());
        self
    }
    /// Accept only these payload IDs in this element and its passive descendants.
    pub fn drop_target_accepting(mut self, payloads: impl IntoIterator<Item = u64>) -> Self {
        self.drop_target = Some(DropTarget::accepting(payloads));
        self
    }
    /// Append a CSS class name (without a leading `.`).
    pub fn class(mut self, name: impl Into<String>) -> Self {
        self.classes.push(name.into());
        self
    }
    /// Set the CSS style ID (without a leading `#`), independent of `ElementId`.
    pub fn style_id(mut self, name: impl Into<String>) -> Self {
        self.style_id = Some(name.into());
        self
    }
    /// Replace this element's child list.
    pub fn children(mut self, children: Vec<Self>) -> Self {
        self.children = children;
        self
    }
    /// Create an expanding transparent spacer that consumes remaining row or column space.
    pub fn spacer(id: u64) -> Self {
        Self::new(id, Widget::Panel)
            .without_surface()
            .layout(Layout::new().width(Length::Fill).height(Length::Fill))
    }
    /// Set the inline fallback [`Style`].
    pub fn style(mut self, style: Style) -> Self {
        self.style = style;
        self
    }
    /// Set whether this element and its subtree accept input.
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }
    /// Set whether this element is visible during layout and painting.
    pub fn visible(mut self, visible: bool) -> Self {
        self.visible = visible;
        self
    }
    /// Set optional hover tooltip text.
    pub fn tooltip(mut self, tooltip: impl Into<String>) -> Self {
        self.tooltip = Some(tooltip.into());
        self
    }
    /// Enable or disable grapheme-aware `…` truncation when text overflows its box.
    pub fn ellipsize(mut self, ellipsize: bool) -> Self {
        self.ellipsize = ellipsize;
        self
    }
    /// Set explicit semantic metadata on this element.
    pub fn semantics(mut self, semantics: super::Semantics) -> Self {
        self.semantics = semantics;
        self
    }
    /// Append multiple CSS class names.
    pub fn classes<I, S>(mut self, classes: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.classes.extend(classes.into_iter().map(Into::into));
        self
    }
    /// Set the element's [`Layout`].
    pub fn layout(mut self, layout: Layout) -> Self {
        self.layout = layout;
        self
    }
}

/// Validation and structural errors returned when constructing or mutating a [`Scene`](super::Scene).
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UiError {
    /// Two elements in the scene shared the same [`ElementId`].
    DuplicateId(ElementId),
    /// Element count exceeded [`MAX_ELEMENTS`] (or snapshot command limit).
    TooManyElements,
    /// Tree nesting depth exceeded [`MAX_DEPTH`].
    TooDeep,
    /// Layout metrics, hierarchy rules, or widget type constraints were invalid.
    InvalidLayout,
    /// Numeric range, step, or index parameter was out of bounds.
    InvalidRange,
    /// Text payload exceeded [`MAX_TEXT_BYTES`] or collection text limits.
    TextTooLong,
    /// Popup menu or command palette exceeded [`MAX_MENU_ITEMS`].
    TooManyMenuItems,
    /// Drop-target allowlist exceeded [`MAX_DROP_PAYLOADS`].
    TooManyPayloads,
    /// Target [`ElementId`] does not exist or is ineligible in the scene.
    MissingElement(ElementId),
}
impl std::fmt::Display for UiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "UI validation failed: {self:?}")
    }
}
impl std::error::Error for UiError {}

/// Interactive CSS pseudo-class state flags for one element.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct InteractionState {
    /// Pointer is hovering this element (`:hover`).
    pub hovered: bool,
    /// Element holds surface-active keyboard focus (`:focus`).
    pub focused: bool,
    /// Pointer or activation key is currently pressed (`:pressed` / `:active`).
    pub pressed: bool,
    /// Element holds active pointer capture.
    pub captured: bool,
    /// Element or an ancestor is disabled (`:disabled`).
    pub disabled: bool,
    /// Control or selectable item is selected (`:selected`).
    pub selected: bool,
    /// Menu, dropdown, combo box, or context menu is open (`:expanded`).
    pub expanded: bool,
    /// This element is the source of the active pointer drag (`:dragging`).
    pub dragging: bool,
    /// This element is the compatible drop target under the active pointer drag (`:drop`).
    pub drop_hovered: bool,
}
impl InteractionState {
    /// Set the `hovered` flag.
    pub fn hovered(mut self, hovered: bool) -> Self {
        self.hovered = hovered;
        self
    }
    /// Set the `focused` flag.
    pub fn focused(mut self, focused: bool) -> Self {
        self.focused = focused;
        self
    }
    /// Set the `pressed` flag.
    pub fn pressed(mut self, pressed: bool) -> Self {
        self.pressed = pressed;
        self
    }
    /// Set the `captured` flag.
    pub fn captured(mut self, captured: bool) -> Self {
        self.captured = captured;
        self
    }
    /// Set the `disabled` flag.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
    /// Set the `selected` flag.
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }
    /// Set the `expanded` flag.
    pub fn expanded(mut self, expanded: bool) -> Self {
        self.expanded = expanded;
        self
    }
    /// Set the `dragging` flag.
    pub fn dragging(mut self, dragging: bool) -> Self {
        self.dragging = dragging;
        self
    }
    /// Set the `drop_hovered` flag.
    pub fn drop_hovered(mut self, drop_hovered: bool) -> Self {
        self.drop_hovered = drop_hovered;
        self
    }
}

/// Glyph-derived caret positions in logical coordinates. Byte offsets are UTF-8 boundaries.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Caret {
    /// UTF-8 byte offset within the measured display text.
    pub byte: usize,
    /// Horizontal caret offset in logical pixels relative to text origin.
    pub x: f32,
    /// Vertical caret top offset in logical pixels relative to text origin.
    pub y: f32,
    /// Line/caret height in logical pixels.
    pub height: f32,
}
/// Measured text block dimensions and glyph-derived caret positions.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextLayout {
    /// Measured `[width, height]` in logical pixels.
    pub size: [f32; 2],
    /// Caret positions indexed by UTF-8 byte boundaries in the measured string.
    pub carets: Vec<Caret>,
}
impl TextLayout {
    /// Look up the [`Caret`] geometry at UTF-8 `byte` offset, if present.
    pub fn caret(&self, byte: usize) -> Option<Caret> {
        self.carets.iter().find(|c| c.byte == byte).copied()
    }
    /// Return the nearest UTF-8 byte offset for 2D local coordinates `(x, y)`.
    pub fn hit_at(&self, x: f32, y: f32) -> usize {
        self.carets
            .iter()
            .min_by(|a, b| {
                let distance = |c: &Caret| {
                    let dy = if y < c.y {
                        c.y - y
                    } else if y > c.y + c.height {
                        y - c.y - c.height
                    } else {
                        0.0
                    };
                    (dy, (c.x - x).abs())
                };
                let a = distance(a);
                let b = distance(b);
                a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1))
            })
            .map_or(0, |c| c.byte)
    }
    /// Return the nearest UTF-8 byte offset along a single line at horizontal offset `x`.
    pub fn hit(&self, x: f32) -> usize {
        self.carets
            .iter()
            .min_by(|a, b| (a.x - x).abs().total_cmp(&(b.x - x).abs()))
            .map_or(0, |c| c.byte)
    }
}
/// Implemented by the renderer's text engine; layout and painting use the same fonts.
pub trait TextMeasurer {
    /// Measure a plain text string constrained to maximum logical `width`.
    fn measure(&mut self, text: &str, style: &TextStyle, width: f32) -> TextLayout;
    /// Measure a rich paragraph of [`TextSpan`](crate::TextSpan)s constrained to logical `width`.
    fn measure_spans(
        &mut self,
        spans: &[crate::TextSpan],
        style: &TextStyle,
        width: f32,
    ) -> TextLayout;
}

/// Platform IME purpose hint for a focused text input field.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum TextPurpose {
    /// Ordinary text entry.
    #[default]
    Normal,
    /// Masked password entry (host suppresses surrounding text).
    Password,
    /// Multiline text editor.
    Multiline,
    /// Search box.
    Search,
    /// Numeric input.
    Number,
}

/// Focused text-input state exported for IME bridging by [`Scene::text_input_state`](super::Scene::text_input_state).
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq)]
pub struct TextInputState {
    /// IME input purpose hint.
    pub purpose: TextPurpose,
    /// Focused text-input element ID.
    pub id: ElementId,
    /// Visible or empty (for password fields) surrounding text.
    pub text: String,
    /// Caret byte offset within [`TextInputState::text`].
    pub cursor: usize,
    /// Selection anchor byte offset within [`TextInputState::text`].
    pub anchor: usize,
    /// Caret bounding rectangle in logical scene coordinates for IME candidate placement.
    pub cursor_rectangle: crate::Rect,
}
