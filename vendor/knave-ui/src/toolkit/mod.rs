//! Retained application UI scenes. Coordinates are logical pixels; no desktop IPC is performed here.
//!
//! Guides for [`Scene`], [`Element`], layout, and widgets live on the
//! [Knave UI documentation site](https://knave-de.github.io/ui/overview/).
mod collection;
mod collection_paint;
mod color_picker;
mod combo;
mod components;
mod icons;
pub use icons::{IconVariant, TablerIcon};
mod context_menu;
mod css;
use css::Stylesheet;
pub use css::{Chroma, ComputedStyle, Contrast, StylesheetError, Theme, ThemePolicy};
mod cursor;
mod snapshot;
pub use snapshot::*;
mod navigation;
pub use collection::*;
pub use color_picker::*;
pub use navigation::*;
mod disclosure;
mod drag_drop;
mod feedback;
pub use components::*;
pub use disclosure::*;
mod input;
mod layout;
mod model;
mod selection;
mod semantics;
pub use selection::*;
pub use semantics::*;
mod paint;
mod text_edit;
pub mod theme_file;

use crate::{Color, DisplayList, Rect};
pub use input::{Action, EventResult, Input, Key, KeyModifiers};
pub use model::*;
use std::collections::BTreeMap;
use std::sync::Mutex;
pub use text_edit::{InputMode, TextEdit, TextValidation};

/// Cumulative layout, paint, and measurement counters exposed by [`Scene::stats`].
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SceneStats {
    /// Total layout passes executed.
    pub layouts: u64,
    /// Total display-list paint passes executed.
    pub paints: u64,
    /// Total text measurement calls issued during layout.
    pub measured_texts: u64,
    /// Number of visible elements visited in the most recent paint pass.
    pub visible_elements: usize,
}
#[derive(Clone, Debug)]
struct Node {
    element: Element,
    parent: Option<usize>,
    children: Vec<usize>,
    bounds: Rect,
    clip: Option<Rect>,
    parent_clip: Option<Rect>,
    natural: [f32; 2],
    scroll: f32,
    scroll_max: f32,
    text: TextLayout,
    text_offset: f32,
    text_scroll_y: f32,
    toast_remaining: std::time::Duration,
}
#[derive(Clone, Copy, Debug)]
struct Capture {
    id: ElementId,
    origin: [f32; 2],
    offset: [f32; 2],
    value: f64,
    started: bool,
}
#[derive(Clone, Debug)]
struct MenuState {
    anchor: Option<[f32; 2]>,
    owner: ElementId,
    highlighted: Option<usize>,
    pressed: Option<usize>,
    scroll: f32,
    bounds: Rect,
    /// Widest row (label, shortcut and padding), measured at paint time.
    content_width: f32,
}

/// Owns scene structure, widget values and input state. Storage is bounded by `MAX_ELEMENTS`.
pub struct Scene {
    theme: Theme,
    theme_policy: ThemePolicy,
    stylesheet: Stylesheet,
    style_cache: Mutex<Vec<Option<(InteractionState, ComputedStyle)>>>,
    /// Per-node ellipsis results, reused while text, box size and style are unchanged.
    ellipsis_cache: Vec<Option<paint::Ellipsis>>,
    stylesheet_override: String,
    desktop_stylesheet: String,
    user_theme_stylesheet: String,
    clock: std::time::Duration,
    nodes: Vec<Node>,
    order: Vec<usize>,
    indices: BTreeMap<ElementId, usize>,
    viewport: Rect,
    focus: Option<ElementId>,
    surface_focused: bool,
    focus_visible: bool,
    hover: Option<ElementId>,
    capture: Option<Capture>,
    drag: Option<drag_drop::DragState>,
    key_pressed: Option<ElementId>,
    pointer: [f32; 2],
    pointer_inside: bool,
    last_click: Option<(ElementId, [f32; 2], std::time::Duration, u8)>,
    menu: Option<MenuState>,
    scopes: Vec<(ElementId, Option<ElementId>)>,
    measure_dirty: bool,
    layout_dirty: bool,
    paint_dirty: bool,
    list: DisplayList,
    overlay_start: usize,
    stats: SceneStats,
    /// Enables visual layout/bounds inspection overlays when `true`.
    pub inspect: bool,
}
impl Scene {
    /// Atomically replace application CSS rules over the selected theme defaults.
    /// Omitted declarations retain their defaults; invalid replacements preserve the active sheet.
    pub fn set_stylesheet(&mut self, source: &str) -> Result<(), StylesheetError> {
        let next = Stylesheet::for_theme_policy_layers(
            self.theme_policy,
            &self.desktop_stylesheet,
            &self.user_theme_stylesheet,
            source,
        )?;
        self.update_stylesheet(next);
        self.stylesheet_override = source.to_owned();
        Ok(())
    }

    /// Select a bundled base palette while retaining and revalidating application CSS.
    /// Invalid combined styles leave the current theme and stylesheet active.
    pub fn set_theme(&mut self, theme: Theme) -> Result<(), StylesheetError> {
        let policy = ThemePolicy {
            scheme: theme,
            ..self.theme_policy
        };
        let next = Stylesheet::for_theme_policy_layers(
            policy,
            &self.desktop_stylesheet,
            &self.user_theme_stylesheet,
            &self.stylesheet_override,
        )?;
        self.update_stylesheet(next);
        self.theme = theme;
        self.theme_policy = policy;
        Ok(())
    }

    /// Atomically apply a desktop palette and CSS below application overrides.
    pub fn set_desktop_theme(&mut self, theme: Theme, source: &str) -> Result<(), StylesheetError> {
        self.set_theme_stylesheets(theme, source, &self.user_theme_stylesheet.clone())
    }

    /// Atomically apply toolkit defaults, shell CSS, the selected named theme,
    /// and any application CSS in increasing precedence order.
    pub fn set_theme_stylesheets(
        &mut self,
        theme: Theme,
        shell: &str,
        user_theme: &str,
    ) -> Result<(), StylesheetError> {
        self.set_theme_policy_stylesheets(
            ThemePolicy::new(theme, Contrast::Standard, Chroma::FullColor),
            shell,
            user_theme,
        )
    }

    /// Atomically apply a scheme and accessibility palette with stylesheet layers.
    pub fn set_theme_policy_stylesheets(
        &mut self,
        policy: ThemePolicy,
        shell: &str,
        user_theme: &str,
    ) -> Result<(), StylesheetError> {
        let next = Stylesheet::for_theme_policy_layers(
            policy,
            shell,
            user_theme,
            &self.stylesheet_override,
        )?;
        self.update_stylesheet(next);
        self.theme = policy.scheme;
        self.theme_policy = policy;
        self.desktop_stylesheet = shell.to_owned();
        self.user_theme_stylesheet = user_theme.to_owned();
        Ok(())
    }

    /// Returns the active desktop CSS layer.
    pub fn desktop_stylesheet(&self) -> &str {
        &self.desktop_stylesheet
    }

    /// Returns the active named-theme CSS layer.
    pub fn user_theme_stylesheet(&self) -> &str {
        &self.user_theme_stylesheet
    }

    /// Returns the currently selected bundled palette.
    pub fn theme(&self) -> Theme {
        self.theme
    }

    /// Returns the active [`ThemePolicy`] (scheme, contrast, and chroma).
    pub fn theme_policy(&self) -> ThemePolicy {
        self.theme_policy
    }

    fn update_stylesheet(&mut self, next: Stylesheet) {
        if !self.stylesheet.same_as(&next) {
            self.clear_style_cache();
            let old = self
                .nodes
                .iter()
                .map(|n| self.computed_style(n.element.id))
                .collect::<Vec<_>>();
            let _previous = std::mem::replace(&mut self.stylesheet, next);
            self.clear_style_cache();
            let new = self
                .nodes
                .iter()
                .map(|n| self.computed_style(n.element.id))
                .collect::<Vec<_>>();
            let changed = old != new;
            if changed {
                let metrics_changed = old.iter().zip(&new).any(|(a, b)| {
                    a.as_ref().zip(b.as_ref()).is_some_and(|(a, b)| {
                        a.width != b.width
                            || a.height != b.height
                            || a.min_width != b.min_width
                            || a.max_width != b.max_width
                            || a.min_height != b.min_height
                            || a.max_height != b.max_height
                            || a.padding != b.padding
                            || a.borders != b.borders
                            || a.margin != b.margin
                            || a.gap != b.gap
                            || a.style.text.font_family != b.style.text.font_family
                            || a.style.text.font_size != b.style.text.font_size
                            || a.style.text.line_height != b.style.text.line_height
                            || a.style.text.weight != b.style.text.weight
                            || a.style.text.font_style != b.style.text.font_style
                            || a.style.text.wrap != b.style.text.wrap
                            || a.style.text.align != b.style.text.align
                    })
                });
                if metrics_changed {
                    self.invalidate_layout();
                } else {
                    self.paint_dirty = true;
                }
            } else {
                self.paint_dirty = true;
            }
        }
    }
    /// Compute the effective CSS style and layout overrides for element `id` using its live interaction state.
    pub fn computed_style(&self, id: ElementId) -> Option<ComputedStyle> {
        self.computed_style_for(id, self.interaction(id)?)
    }
    /// Compute the effective CSS style and layout overrides for element `id` under `state`.
    pub fn computed_style_for(
        &self,
        id: ElementId,
        state: InteractionState,
    ) -> Option<ComputedStyle> {
        let index = *self.indices.get(&id)?;
        {
            let cache = self.style_cache.lock().unwrap_or_else(|e| e.into_inner());
            if let Some((cached_state, style)) = cache.get(index).and_then(Option::as_ref)
                && *cached_state == state
            {
                return Some(style.clone());
            }
        }
        let style = css::compute(self, id, state)?;
        let mut cache = self.style_cache.lock().unwrap_or_else(|e| e.into_inner());
        cache.resize(self.nodes.len(), None);
        cache[index] = Some((state, style.clone()));
        Some(style)
    }
    /// Per-node inputs to CSS state matching that input handling can change.
    /// The flag is scene-wide state that CSS reads (keyboard focus visibility).
    pub(super) fn style_keys(&self) -> (bool, Vec<(InteractionState, u8)>) {
        let nodes = self
            .nodes
            .iter()
            .map(|node| {
                (
                    self.interaction(node.element.id).unwrap_or_default(),
                    css::element_state_bits(&node.element),
                )
            })
            .collect();
        (self.focus_visible, nodes)
    }
    /// Drop cached styles for nodes whose state changed and for their descendants,
    /// whose descendant selectors and inherited properties depend on that state.
    pub(super) fn invalidate_changed_styles(&self, before: &(bool, Vec<(InteractionState, u8)>)) {
        let (focus_visible, before) = before;
        if *focus_visible != self.focus_visible || before.len() != self.nodes.len() {
            self.clear_style_cache();
            return;
        }
        let (_, after) = self.style_keys();
        let stack: Vec<usize> = (0..after.len())
            .filter(|&i| after[i] != before[i])
            .collect();
        if stack.is_empty() {
            return;
        }
        self.invalidate_styles_below(stack);
    }
    /// Drop cached styles for `roots` and all of their descendants.
    pub(super) fn invalidate_styles_below(&self, mut stack: Vec<usize>) {
        let mut cache = self.style_cache.lock().unwrap_or_else(|e| e.into_inner());
        while let Some(i) = stack.pop() {
            if let Some(entry) = cache.get_mut(i) {
                *entry = None;
            }
            stack.extend_from_slice(&self.nodes[i].children);
        }
    }
    pub(super) fn clear_style_cache(&self) {
        self.style_cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
    }
    pub(super) fn auxiliary_style(&self, kind: &str) -> ComputedStyle {
        css::auxiliary(self, kind)
    }
    /// Resolve a named CSS color from the active built-in and custom theme layers.
    pub fn theme_color(&self, name: &str) -> Option<Color> {
        css::theme_color(self, name)
    }
    /// Resolve a named CSS custom property from the active theme layers.
    /// This is useful for non-color tokens such as shadows and lengths.
    pub fn theme_value(&self, name: &str) -> Option<String> {
        css::theme_value(self, name)
    }
    fn paragraph_text_len(&self, index: usize) -> usize {
        let node = &self.nodes[index];
        let base = match &node.element.widget {
            Widget::Paragraph(spans) => spans.iter().map(|s| s.text.len()).sum(),
            _ => 0,
        };
        node.children.iter().fold(base, |sum, child| {
            sum.saturating_add(self.nodes[*child].element.widget.label().len())
        })
    }
    pub(super) fn paragraph_spans(&self, index: usize) -> Vec<crate::TextSpan> {
        let node = &self.nodes[index];
        let Widget::Paragraph(existing) = &node.element.widget else {
            return Vec::new();
        };
        let mut spans = existing.clone();
        for &child in &node.children {
            let child = &self.nodes[child];
            if !child.element.visible || child.element.component != Some(ComponentKind::Span) {
                continue;
            }
            if let Widget::Text(text) = &child.element.widget {
                let style = self
                    .computed_style(child.element.id)
                    .map(|s| s.style.text)
                    .unwrap_or_else(|| child.element.style.text.clone());
                spans.push(crate::TextSpan {
                    text: text.clone(),
                    color: Some(style.color),
                    weight: style.weight,
                    font_family: Some(style.font_family),
                    font_style: Some(style.font_style),
                    font_size: Some(style.font_size),
                    line_height: Some(style.line_height),
                });
            }
        }
        spans
    }
    /// Resolve layout metrics from a matching interaction-state cache entry or CSS.
    pub(super) fn effective_layout(&self, index: usize) -> Layout {
        let mut layout = self.nodes[index].element.layout;
        let id = self.nodes[index].element.id;
        let state = self.interaction(id).unwrap();
        let cached = {
            let cache = self.style_cache.lock().unwrap_or_else(|e| e.into_inner());
            cache
                .get(index)
                .and_then(Option::as_ref)
                .filter(|(cached_state, _)| *cached_state == state)
                .map(|(_, style)| apply_layout_style(&mut layout, style))
        };
        if cached.is_none()
            && let Some(style) = self.computed_style_for(id, state)
        {
            apply_layout_style(&mut layout, &style);
        }
        layout
    }
    /// Validate `root` and construct a retained [`Scene`] initialized with [`Theme::Dark`].
    pub fn new(root: Element) -> Result<Self, UiError> {
        let mut result = Self {
            theme: Theme::Dark,
            theme_policy: ThemePolicy::default(),
            stylesheet: Stylesheet::for_theme(Theme::Dark, "", "")
                .expect("bundled dark stylesheet is valid"),
            style_cache: Mutex::new(Vec::new()),
            ellipsis_cache: Vec::new(),
            stylesheet_override: String::new(),
            desktop_stylesheet: String::new(),
            user_theme_stylesheet: String::new(),
            clock: std::time::Duration::ZERO,
            nodes: Vec::new(),
            order: Vec::new(),
            indices: BTreeMap::new(),
            viewport: Rect::default(),
            focus: None,
            surface_focused: true,
            focus_visible: false,
            hover: None,
            capture: None,
            drag: None,
            key_pressed: None,
            pointer: [0.0; 2],
            pointer_inside: false,
            last_click: None,
            menu: None,
            scopes: Vec::new(),
            measure_dirty: true,
            layout_dirty: true,
            paint_dirty: true,
            list: DisplayList::default(),
            overlay_start: 0,
            stats: SceneStats::default(),
            inspect: false,
        };
        result.add(root, None, 0)?;
        Ok(result)
    }
    fn add(
        &mut self,
        mut element: Element,
        parent: Option<usize>,
        depth: usize,
    ) -> Result<usize, UiError> {
        if self.nodes.len() >= MAX_ELEMENTS {
            return Err(UiError::TooManyElements);
        }
        if depth >= MAX_DEPTH {
            return Err(UiError::TooDeep);
        }
        validate(&element)?;
        if element.component == Some(ComponentKind::Span) {
            if !matches!(element.widget, Widget::Text(_))
                || !element.children.is_empty()
                || !parent
                    .is_some_and(|p| matches!(self.nodes[p].element.widget, Widget::Paragraph(_)))
            {
                return Err(UiError::InvalidLayout);
            }
        } else if parent
            .is_some_and(|p| matches!(self.nodes[p].element.widget, Widget::Paragraph(_)))
        {
            return Err(UiError::InvalidLayout);
        }
        if element.component == Some(ComponentKind::Span)
            && parent.is_some_and(|p| {
                self.paragraph_text_len(p)
                    .saturating_add(element.widget.label().len())
                    > MAX_TEXT_BYTES
            })
        {
            return Err(UiError::TextTooLong);
        }
        if self.indices.contains_key(&element.id) {
            return Err(UiError::DuplicateId(element.id));
        }
        let children = std::mem::take(&mut element.children);
        let index = self.nodes.len();
        self.indices.insert(element.id, index);
        let toast_remaining = match element.widget {
            Widget::Toast { lifetime, .. } => lifetime,
            _ => std::time::Duration::ZERO,
        };
        self.nodes.push(Node {
            element,
            parent,
            children: Vec::new(),
            bounds: Rect::default(),
            clip: None,
            parent_clip: None,
            natural: [0.0; 2],
            scroll: 0.0,
            scroll_max: 0.0,
            text: TextLayout::default(),
            text_offset: 0.0,
            text_scroll_y: 0.0,
            toast_remaining,
        });
        for child in children {
            let i = self.add(child, Some(index), depth + 1)?;
            self.nodes[index].children.push(i);
        }
        Ok(index)
    }
    /// Return IME text and caret state for the currently focused text input, if any.
    pub fn text_input_state(&self) -> Option<TextInputState> {
        if !self.surface_focused {
            return None;
        }
        let id = self.focus?;
        let node = &self.nodes[self.indices[&id]];
        let (Widget::TextInput(edit) | Widget::ComboBox { edit, .. }) = &node.element.widget else {
            return None;
        };
        let layout = self.effective_layout(self.indices[&id]);
        let style = self
            .computed_style(id)
            .map_or_else(|| node.element.style.clone(), |style| style.style);
        let caret = node.text.caret(edit.cursor()).unwrap_or_default();
        let x = caret.x;
        let password = edit.mode() == InputMode::Password;
        let area = label_content(node.bounds, layout);
        Some(TextInputState {
            purpose: match edit.mode() {
                InputMode::Password => TextPurpose::Password,
                InputMode::Multiline => TextPurpose::Multiline,
                InputMode::Search => TextPurpose::Search,
                InputMode::Numeric { .. } => TextPurpose::Number,
                _ => TextPurpose::Normal,
            },
            id,
            text: if password {
                String::new()
            } else {
                edit.text().to_owned()
            },
            cursor: if password { 0 } else { edit.cursor() },
            anchor: if password { 0 } else { edit.anchor() },
            cursor_rectangle: Rect::new(
                control_content(node.bounds, layout).x + x - node.text_offset,
                area.y
                    + if edit.mode() == InputMode::Multiline {
                        caret.y - node.text_scroll_y
                    } else {
                        ((area.height - style.text.line_height) / 2.0).max(0.0)
                    },
                2.0,
                style.text.line_height.min(area.height).max(1.0),
            ),
        })
    }
    /// Return cumulative layout and paint statistics for this scene.
    pub fn stats(&self) -> SceneStats {
        self.stats
    }
    /// Return the currently focused [`ElementId`], if any.
    pub fn focus(&self) -> Option<ElementId> {
        self.focus
    }
    /// Return the [`ElementId`] holding pointer capture, if any.
    pub fn capture(&self) -> Option<ElementId> {
        self.capture.map(|c| c.id)
    }
    /// Return the most recently laid-out bounds of element `id` in logical pixels.
    pub fn bounds(&self, id: ElementId) -> Option<Rect> {
        self.indices.get(&id).map(|i| self.nodes[*i].bounds)
    }
    /// Borrow the [`Widget`] stored at `id`, if present.
    pub fn widget(&self, id: ElementId) -> Option<&Widget> {
        self.indices
            .get(&id)
            .map(|i| &self.nodes[*i].element.widget)
    }
    /// Return `true` when layout or paint is dirty and a new frame should be rendered.
    pub fn needs_frame(&self) -> bool {
        self.layout_dirty || self.paint_dirty
    }
    /// Replace the [`Layout`] of element `id` and invalidate layout.
    pub fn set_layout(&mut self, id: ElementId, layout: Layout) -> Result<(), UiError> {
        let i = *self.indices.get(&id).ok_or(UiError::MissingElement(id))?;
        let mut next = self.nodes[i].element.clone();
        next.layout = layout;
        validate(&next)?;
        self.nodes[i].element.layout = layout;
        self.invalidate_layout();
        Ok(())
    }
    /// Replace the inline [`Style`] of element `id` and invalidate layout.
    pub fn set_style(&mut self, id: ElementId, style: Style) -> Result<(), UiError> {
        let i = *self.indices.get(&id).ok_or(UiError::MissingElement(id))?;
        let mut next = self.nodes[i].element.clone();
        next.style = style;
        validate(&next)?;
        self.nodes[i].element.style = next.style;
        self.invalidate_layout();
        Ok(())
    }
    /// Replace a text element's content and remeasure it, including inline spans.
    pub fn set_text(&mut self, id: ElementId, text: impl Into<String>) -> Result<(), UiError> {
        let i = *self.indices.get(&id).ok_or(UiError::MissingElement(id))?;
        if !matches!(self.nodes[i].element.widget, Widget::Text(_)) {
            return Err(UiError::InvalidLayout);
        }
        self.set_widget(id, Widget::Text(text.into()))
    }
    /// Replace the [`Widget`] payload of element `id`, cancelling active interaction inside `id`.
    pub fn set_widget(&mut self, id: ElementId, widget: Widget) -> Result<(), UiError> {
        let i = *self.indices.get(&id).ok_or(UiError::MissingElement(id))?;
        if (self.nodes[i].element.component == Some(ComponentKind::Span)
            && !matches!(widget, Widget::Text(_)))
            || (matches!(self.nodes[i].element.widget, Widget::Paragraph(_))
                && !self.nodes[i].children.is_empty()
                && !matches!(widget, Widget::Paragraph(_)))
        {
            return Err(UiError::InvalidLayout);
        }
        if let (Some(parent), Widget::Text(text)) = (self.nodes[i].parent, &widget)
            && self.nodes[i].element.component == Some(ComponentKind::Span)
            && self
                .paragraph_text_len(parent)
                .saturating_sub(self.nodes[i].element.widget.label().len())
                .saturating_add(text.len())
                > MAX_TEXT_BYTES
        {
            return Err(UiError::TextTooLong);
        }
        if let Widget::Paragraph(spans) = &widget
            && spans
                .iter()
                .map(|s| s.text.len())
                .sum::<usize>()
                .saturating_add(
                    self.nodes[i]
                        .children
                        .iter()
                        .map(|c| self.nodes[*c].element.widget.label().len())
                        .sum::<usize>(),
                )
                > MAX_TEXT_BYTES
        {
            return Err(UiError::TextTooLong);
        }
        let mut next = self.nodes[i].element.clone();
        next.widget = widget;
        validate(&next)?;
        self.dismiss_within(i);
        self.cancel_if_within(i);
        self.nodes[i].toast_remaining = match next.widget {
            Widget::Toast { lifetime, .. } => lifetime,
            _ => std::time::Duration::ZERO,
        };
        self.nodes[i].element = next;
        self.invalidate_layout();
        Ok(())
    }
    /// Enable or disable element `id`, dismissing any active popup or capture within it when disabled.
    pub fn set_enabled(&mut self, id: ElementId, enabled: bool) -> Result<(), UiError> {
        let i = *self.indices.get(&id).ok_or(UiError::MissingElement(id))?;
        if !enabled {
            self.dismiss_within(i);
            self.cancel_if_within(i);
        }
        self.nodes[i].element.enabled = enabled;
        self.clear_style_cache();
        self.paint_dirty = true;
        Ok(())
    }
    /// Show or hide element `id`, invalidating layout and dismissing any capture or popup inside it.
    pub fn set_visible(&mut self, id: ElementId, visible: bool) -> Result<(), UiError> {
        let i = *self.indices.get(&id).ok_or(UiError::MissingElement(id))?;
        if !visible {
            self.dismiss_within(i);
            self.cancel_if_within(i);
        }
        self.nodes[i].element.visible = visible;
        self.invalidate_layout();
        Ok(())
    }
    /// Removing a subtree rebuilds the bounded index and drops all of its retained data.
    pub fn remove(&mut self, id: ElementId) -> Result<(), UiError> {
        let i = *self.indices.get(&id).ok_or(UiError::MissingElement(id))?;
        if i == 0 {
            return Err(UiError::InvalidLayout);
        }
        self.dismiss_within(i);
        self.cancel_if_within(i);
        let root = self.export_tree(0, Some(i), None);
        let next = Self::new(root)?;
        self.adopt(next);
        Ok(())
    }
    /// Atomically append a subtree, preserving state for existing element IDs.
    pub fn insert(&mut self, parent: ElementId, child: Element) -> Result<(), UiError> {
        let i = *self
            .indices
            .get(&parent)
            .ok_or(UiError::MissingElement(parent))?;
        let root = self.export_tree(0, None, Some((i, &child)));
        let next = Self::new(root)?;
        self.adopt(next);
        Ok(())
    }
    /// Replace a declarative tree while retaining scroll, focus and active presses for stable IDs.
    pub fn replace(&mut self, root: Element) -> Result<(), UiError> {
        let next = Self::new(root)?;
        self.adopt(next);
        if self.focus.is_some_and(|id| {
            self.indices
                .get(&id)
                .is_none_or(|i| !self.eligible(*i) || !self.focusable(*i))
        }) {
            self.focus = None;
        }
        if self.hover.is_some_and(|id| !self.indices.contains_key(&id)) {
            self.hover = None;
        }
        if self
            .capture
            .is_some_and(|c| !self.indices.contains_key(&c.id))
        {
            self.capture = None;
        }
        if self
            .key_pressed
            .is_some_and(|id| !self.indices.contains_key(&id))
        {
            self.key_pressed = None;
        }
        if self
            .menu
            .as_ref()
            .is_some_and(|m| !self.indices.contains_key(&m.owner))
        {
            self.menu = None;
        }
        self.scopes.retain(|(id, _)| self.indices.contains_key(id));
        Ok(())
    }
    fn export_tree(
        &self,
        i: usize,
        removed: Option<usize>,
        added: Option<(usize, &Element)>,
    ) -> Element {
        let mut e = self.nodes[i].element.clone();
        e.children = self.nodes[i]
            .children
            .iter()
            .filter(|c| Some(**c) != removed)
            .map(|c| self.export_tree(*c, removed, added))
            .collect();
        if let Some((parent, child)) = added
            && parent == i
        {
            e.children.push(child.clone());
        }
        e
    }
    fn adopt(&mut self, mut next: Self) {
        for node in &mut next.nodes {
            if let Some(previous) = self.indices.get(&node.element.id).map(|i| &self.nodes[*i]) {
                node.scroll = previous.scroll;
                node.text_offset = previous.text_offset;
                node.text_scroll_y = previous.text_scroll_y;
                node.toast_remaining = previous.toast_remaining;
            }
        }
        next.theme = self.theme;
        next.theme_policy = self.theme_policy;
        next.stylesheet = std::mem::take(&mut self.stylesheet);
        next.stylesheet_override = std::mem::take(&mut self.stylesheet_override);
        next.desktop_stylesheet = std::mem::take(&mut self.desktop_stylesheet);
        next.user_theme_stylesheet = std::mem::take(&mut self.user_theme_stylesheet);
        next.focus = self.focus;
        next.surface_focused = self.surface_focused;
        next.focus_visible = self.focus_visible;
        next.hover = self.hover;
        next.capture = self.capture;
        let had_drag = self.drag.is_some();
        next.drag = self.drag.take().filter(|drag| {
            next.capture
                .is_some_and(|capture| capture.id == drag.source)
                && next.indices.get(&drag.source).is_some_and(|i| {
                    next.eligible(*i)
                        && next.nodes[*i]
                            .element
                            .drag_source
                            .as_ref()
                            .is_some_and(|source| source.payload == drag.payload)
                })
                && drag
                    .target
                    .is_none_or(|target| next.indices.contains_key(&target))
        });
        if had_drag && next.drag.is_none() {
            // Removing the source or target subtree cancels the gesture rather
            // than allowing a later release to activate the source.
            next.capture = None;
            next.hover = None;
        }
        next.key_pressed = self.key_pressed;
        next.pointer = self.pointer;
        next.pointer_inside = self.pointer_inside;
        next.last_click = self
            .last_click
            .filter(|(id, _, _, _)| next.indices.contains_key(id));
        next.menu = self.menu.take();
        next.scopes = std::mem::take(&mut self.scopes);
        next.stats = self.stats;
        next.inspect = self.inspect;
        next.clock = self.clock;
        *self = next;
    }
    /// Open a [`Widget::Popup`] element, trapping focus if modal and saving the prior focus target.
    pub fn open_popup(&mut self, id: ElementId) -> Result<(), UiError> {
        let i = *self.indices.get(&id).ok_or(UiError::MissingElement(id))?;
        if !matches!(self.nodes[i].element.widget, Widget::Popup { .. }) {
            return Err(UiError::InvalidLayout);
        }
        if self.scopes.iter().any(|(scope, _)| *scope == id) {
            return Ok(());
        }
        self.cancel_capture();
        self.hover = None;
        self.key_pressed = None;
        self.menu = None;
        self.scopes.push((id, self.focus));
        self.nodes[i].element.visible = true;
        self.focus = self.focus_candidates(Some(i)).first().copied();
        self.invalidate_layout();
        Ok(())
    }
    /// Close the topmost open popup and restore focus to the opener if still eligible.
    pub fn close_popup(&mut self) -> Option<ElementId> {
        let (id, previous) = self.scopes.pop()?;
        let i = self.indices[&id];
        self.cancel_if_within(i);
        self.nodes[i].element.visible = false;
        self.focus = previous.filter(|id| self.indices.get(id).is_some_and(|i| self.eligible(*i)));
        self.invalidate_layout();
        Some(id)
    }
    /// Compute the live [`InteractionState`] flags for element `id`.
    pub fn interaction(&self, id: ElementId) -> Option<InteractionState> {
        let i = *self.indices.get(&id)?;
        let node = &self.nodes[i];
        let selected = matches!(
            node.element.widget,
            Widget::Toggle { checked: true, .. }
                | Widget::Checkbox { checked: true, .. }
                | Widget::Selectable { selected: true, .. }
        ) || matches!(&node.element.widget, Widget::Collection(collection) if collection.selected.is_some());
        Some(InteractionState {
            hovered: self.hover == Some(id),
            focused: self.surface_focused && self.focus == Some(id),
            pressed: (self.capture.map(|c| c.id) == Some(id) && self.hover == Some(id))
                || self.key_pressed == Some(id),
            captured: self.capture.map(|c| c.id) == Some(id),
            disabled: !self.eligible(i),
            selected,
            expanded: self.menu.as_ref().is_some_and(|m| m.owner == id),
            dragging: self.drag.as_ref().is_some_and(|drag| drag.source == id),
            drop_hovered: self
                .drag
                .as_ref()
                .and_then(|drag| drag.target)
                .is_some_and(|target| target == id),
        })
    }
    pub(super) fn interaction_style_snapshot(&self) -> Vec<(usize, Option<ComputedStyle>)> {
        self.nodes
            .iter()
            .enumerate()
            .filter(|(index, _)| self.visible(*index))
            .map(|(index, node)| (index, self.computed_style(node.element.id)))
            .collect()
    }
    pub(super) fn finish_interaction_style_change(
        &mut self,
        previous: Vec<(usize, Option<ComputedStyle>)>,
    ) {
        let metrics_changed = previous.iter().any(|(index, before)| {
            before
                .as_ref()
                .zip(self.computed_style(self.nodes[*index].element.id).as_ref())
                .is_some_and(|(before, after)| {
                    before.width != after.width
                        || before.height != after.height
                        || before.min_width != after.min_width
                        || before.max_width != after.max_width
                        || before.min_height != after.min_height
                        || before.max_height != after.max_height
                        || before.padding != after.padding
                        || before.borders != after.borders
                        || before.margin != after.margin
                        || before.gap != after.gap
                        || before.style.text.font_family != after.style.text.font_family
                        || before.style.text.font_size != after.style.text.font_size
                        || before.style.text.line_height != after.style.text.line_height
                        || before.style.text.weight != after.style.text.weight
                        || before.style.text.font_style != after.style.text.font_style
                        || before.style.text.wrap != after.style.text.wrap
                        || before.style.text.align != after.style.text.align
                })
        });
        if metrics_changed {
            self.invalidate_layout();
        } else {
            self.paint_dirty = true;
        }
    }
    fn invalidate_layout(&mut self) {
        self.clear_style_cache();
        self.measure_dirty = true;
        self.invalidate_positions();
    }
    fn invalidate_positions(&mut self) {
        self.layout_dirty = true;
        self.paint_dirty = true;
    }
    fn within(&self, mut child: usize, parent: usize) -> bool {
        loop {
            if child == parent {
                return true;
            }
            match self.nodes[child].parent {
                Some(i) => child = i,
                None => return false,
            }
        }
    }
    fn eligible(&self, mut i: usize) -> bool {
        loop {
            let e = &self.nodes[i].element;
            if !e.visible || !e.enabled {
                return false;
            }
            match self.nodes[i].parent {
                Some(p) => i = p,
                None => return true,
            }
        }
    }
    fn visible(&self, mut i: usize) -> bool {
        loop {
            if !self.nodes[i].element.visible {
                return false;
            }
            match self.nodes[i].parent {
                Some(p) => i = p,
                None => return true,
            }
        }
    }
    fn modal_root(&self) -> Option<usize> {
        self.scopes.iter().rev().find_map(|(id, _)| {
            let i = *self.indices.get(id)?;
            matches!(self.nodes[i].element.widget, Widget::Popup { modal: true }).then_some(i)
        })
    }
    fn focusable(&self, i: usize) -> bool {
        let element = &self.nodes[i].element;
        element.widget.focusable() || element.drag_source.is_some()
    }
    fn focus_candidates(&self, root: Option<usize>) -> Vec<ElementId> {
        let root = root.or_else(|| self.modal_root());
        self.nodes
            .iter()
            .enumerate()
            .filter(|(i, _)| {
                self.focusable(*i)
                    && self.group_tab_stop(*i)
                    && self.eligible(*i)
                    && root.is_none_or(|r| self.within(*i, r))
            })
            .map(|(_, n)| n.element.id)
            .collect()
    }
    fn dismiss_within(&mut self, parent: usize) {
        if let Some(first) = self
            .scopes
            .iter()
            .position(|(id, _)| self.within(self.indices[id], parent))
        {
            while self.scopes.len() > first {
                self.close_popup();
            }
        }
    }
    fn cancel_if_within(&mut self, parent: usize) {
        if self.capture.is_some_and(|c| {
            self.indices
                .get(&c.id)
                .is_some_and(|i| self.within(*i, parent))
        }) {
            self.cancel_capture();
        }
        if self
            .focus
            .is_some_and(|id| self.within(self.indices[&id], parent))
        {
            self.focus = None;
        }
        if self
            .hover
            .is_some_and(|id| self.within(self.indices[&id], parent))
        {
            self.hover = None;
        }
        if self
            .key_pressed
            .is_some_and(|id| self.within(self.indices[&id], parent))
        {
            self.key_pressed = None;
        }
        if self
            .menu
            .as_ref()
            .is_some_and(|m| self.within(self.indices[&m.owner], parent))
        {
            self.menu = None;
        }
        if self
            .last_click
            .is_some_and(|(id, _, _, _)| self.within(self.indices[&id], parent))
        {
            self.last_click = None;
        }
    }
    fn build_paint_order(&self) -> Vec<usize> {
        let mut order = Vec::with_capacity(self.nodes.len());
        fn walk(s: &Scene, i: usize, order: &mut Vec<usize>) {
            if !s.nodes[i].element.visible {
                return;
            }
            order.push(i);
            if matches!(s.nodes[i].element.widget, Widget::Paragraph(_)) {
                return;
            }
            for c in &s.nodes[i].children {
                if !matches!(s.nodes[*c].element.widget, Widget::Popup { .. }) {
                    walk(s, *c, order);
                }
            }
        }
        walk(self, 0, &mut order);
        for (id, _) in &self.scopes {
            walk(self, self.indices[id], &mut order);
        }
        order
    }
}
/// Copy the layout-affecting fields of a computed CSS style onto an element layout.
fn apply_layout_style(layout: &mut Layout, style: &ComputedStyle) {
    if style.padding_explicit {
        layout.padding_edges = Some(style.padding);
    }
    layout.border_edges = Insets {
        top: style.borders.top.width,
        right: style.borders.right.width,
        bottom: style.borders.bottom.width,
        left: style.borders.left.width,
    };
    layout.margin = style.margin;
    layout.gap = style.gap;
    layout.width = style.width;
    layout.height = style.height;
    layout.min_width = style.min_width;
    layout.max_width = style.max_width;
    layout.min_height = style.min_height;
    layout.max_height = style.max_height;
}
fn validate(e: &Element) -> Result<(), UiError> {
    let l = e.layout;
    drag_drop::validate_element_drag_data(e)?;
    if matches!(e.widget, Widget::Pagination { page, pages } if pages == 0 || page >= pages || pages > MAX_COLLECTION_ITEMS)
    {
        return Err(UiError::InvalidRange);
    }
    if e.color_channel.is_some_and(|c| c.channel >= 4) {
        return Err(UiError::InvalidRange);
    }
    if let Widget::Collection(c) = &e.widget {
        c.validate()?;
    }
    if matches!(e.widget, Widget::Progress { value: Some(v) } if !v.is_finite() || !(0.0..=1.0).contains(&v))
    {
        return Err(UiError::InvalidRange);
    }
    if matches!(e.widget, Widget::Toast { lifetime, .. } if lifetime.is_zero() || lifetime > std::time::Duration::from_secs(86400))
    {
        return Err(UiError::InvalidRange);
    }
    if e.split_layout.is_some_and(|s| {
        !s.min_pane.is_finite() || !(0.0..=MAX_LAYOUT_METRIC).contains(&s.min_pane)
    }) {
        return Err(UiError::InvalidLayout);
    }
    if [&e.semantics.name, &e.semantics.description]
        .iter()
        .any(|s| s.as_ref().is_some_and(|s| s.len() > MAX_TEXT_BYTES))
    {
        return Err(UiError::TextTooLong);
    }
    if matches!(
        e.selection_group,
        Some(SelectionGroup::IconGrid { columns }) if columns == 0 || columns > MAX_ELEMENTS
    ) {
        return Err(UiError::InvalidLayout);
    }
    if !e.style.radius.is_finite()
        || e.style.radius < 0.0
        || e.style.radius > MAX_LAYOUT_METRIC
        || !e.style.opacity.is_finite()
        || !(0.0..=1.0).contains(&e.style.opacity)
        || !e.style.text.font_size.is_finite()
        || e.style.text.font_size <= 0.0
        || e.style.text.font_size > MAX_LAYOUT_METRIC
        || !e.style.text.line_height.is_finite()
        || e.style.text.line_height <= 0.0
        || e.style.text.line_height > MAX_LAYOUT_METRIC
        || e.style.text.font_family.len() > 256
    {
        return Err(UiError::InvalidLayout);
    }
    if !l.margin.valid()
        || !l.border_edges.valid()
        || !l.insets().valid()
        || e.style.radii.is_some_and(|r| {
            [r.top_left, r.top_right, r.bottom_left, r.bottom_right]
                .iter()
                .any(|v| !v.is_finite() || !(0.0..=MAX_LAYOUT_METRIC).contains(v))
        })
    {
        return Err(UiError::InvalidLayout);
    }
    if [l.padding, l.gap]
        .into_iter()
        .any(|v| !v.is_finite() || !(0.0..=MAX_LAYOUT_METRIC).contains(&v))
        || l.offset
            .iter()
            .any(|v| !v.is_finite() || v.abs() > MAX_LAYOUT_METRIC)
        || [l.width, l.height].into_iter().any(|v| {
            matches!(
                v,
                Length::Px(x) | Length::Percent(x)
                    if !x.is_finite() || !(0.0..=MAX_LAYOUT_METRIC).contains(&x)
            )
        })
        || [l.min_width, l.max_width, l.min_height, l.max_height]
            .into_iter()
            .flatten()
            .any(|v| !v.is_finite() || !(0.0..=MAX_LAYOUT_METRIC).contains(&v))
        || matches!(l.flow, Flow::Grid { columns: 0 })
    {
        return Err(UiError::InvalidLayout);
    }
    if e.tooltip.as_ref().is_some_and(|s| s.len() > MAX_TEXT_BYTES)
        || e.widget.label().len() > MAX_TEXT_BYTES
    {
        return Err(UiError::TextTooLong);
    }
    if e.classes.len() > 64
        || e.classes.iter().any(|c| c.is_empty() || c.len() > 128)
        || e.style_id
            .as_ref()
            .is_some_and(|id| id.is_empty() || id.len() > 128)
    {
        return Err(UiError::InvalidLayout);
    }
    if let Widget::Paragraph(spans) = &e.widget
        && spans.iter().map(|s| s.text.len()).sum::<usize>() > MAX_TEXT_BYTES
    {
        return Err(UiError::TextTooLong);
    }
    if let Widget::ComboBox { items, .. } = &e.widget {
        if items.len() > MAX_MENU_ITEMS {
            return Err(UiError::TooManyMenuItems);
        }
        let mut ids = std::collections::BTreeSet::new();
        for item in items {
            if let MenuItem::Option { id, label, .. } = item {
                if label.len() > MAX_TEXT_BYTES {
                    return Err(UiError::TextTooLong);
                }
                if !ids.insert(*id) {
                    return Err(UiError::InvalidLayout);
                }
            }
        }
    }
    if let Some(items) = e.widget.menu() {
        if items.len() > MAX_MENU_ITEMS {
            return Err(UiError::TooManyMenuItems);
        }
        let mut ids = std::collections::BTreeSet::new();
        for item in items {
            if let MenuItem::Option { id, label, .. } = item {
                if label.len() > MAX_TEXT_BYTES {
                    return Err(UiError::TextTooLong);
                }
                if !ids.insert(*id) {
                    return Err(UiError::InvalidLayout);
                }
            }
        }
    }
    Ok(())
}
fn contains(r: Rect, p: [f32; 2]) -> bool {
    r.is_finite_positive()
        && p[0] >= r.x
        && p[0] < r.x + r.width
        && p[1] >= r.y
        && p[1] < r.y + r.height
}
fn inset(r: Rect, p: f32) -> Rect {
    Rect::new(
        r.x + p,
        r.y + p,
        (r.width - 2.0 * p).max(0.0),
        (r.height - 2.0 * p).max(0.0),
    )
}

fn control_content(bounds: Rect, layout: Layout) -> Rect {
    if layout.padding_edges.is_some() || layout.padding != 0.0 {
        layout.insets().apply(bounds)
    } else {
        layout.border_edges.apply(inset(bounds, 10.0))
    }
}

fn label_content(bounds: Rect, layout: Layout) -> Rect {
    if layout.padding_edges.is_some() || layout.padding != 0.0 {
        layout.insets().apply(bounds)
    } else {
        layout
            .border_edges
            .apply(Insets::symmetric(0.0, 10.0).apply(bounds))
    }
}
