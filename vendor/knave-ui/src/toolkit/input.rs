use super::*;

/// Keyboard modifier flags active when an input event occurred.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct KeyModifiers {
    /// Shift key state.
    pub shift: bool,
    /// Control key state.
    pub control: bool,
    /// Alt / Option key state.
    pub alt: bool,
    /// Super / Command / Logo key state.
    pub logo: bool,
}
impl KeyModifiers {
    /// Returns `true` when no modifier keys are held.
    pub fn is_empty(self) -> bool {
        !self.shift && !self.control && !self.alt && !self.logo
    }

    /// Returns `true` when the platform's primary shortcut modifier is held
    /// (`logo` on macOS, `control` on Linux and other platforms).
    pub fn primary(self) -> bool {
        #[cfg(target_os = "macos")]
        {
            self.logo
        }
        #[cfg(not(target_os = "macos"))]
        {
            self.control
        }
    }
}
/// Logical keyboard keys recognized by [`Scene::event`].
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Key {
    /// Tab key.
    Tab,
    /// Enter / Return key.
    Enter,
    /// Spacebar key.
    Space,
    /// Escape key.
    Escape,
    /// Left arrow key.
    Left,
    /// Right arrow key.
    Right,
    /// Up arrow key.
    Up,
    /// Down arrow key.
    Down,
    /// Home key.
    Home,
    /// End key.
    End,
    /// PageUp key.
    PageUp,
    /// PageDown key.
    PageDown,
    /// Insert key.
    Insert,
    /// Backspace key.
    Backspace,
    /// Forward Delete key.
    Delete,
    /// Normalized character key (constructed via [`Key::char`]).
    Character(char),
    /// Dedicated context-menu key.
    ContextMenu,
    /// F1 function key.
    F1,
    /// F2 function key.
    F2,
    /// F3 function key.
    F3,
    /// F4 function key.
    F4,
    /// F5 function key.
    F5,
    /// F6 function key.
    F6,
    /// F7 function key.
    F7,
    /// F8 function key.
    F8,
    /// F9 function key.
    F9,
    /// F10 function key.
    F10,
    /// F11 function key.
    F11,
    /// F12 function key.
    F12,
    /// Any other unmapped key.
    Other,
}
impl Key {
    /// Construct a normalized lowercase [`Key::Character`] variant.
    pub fn char(c: char) -> Self {
        Self::Character(c.to_lowercase().next().unwrap_or(c))
    }
}
/// Input events delivered to [`Scene::event`] in logical pixel coordinates.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq)]
pub enum Input {
    /// Pointer moved to logical coordinates `[x, y]`.
    PointerMove([f32; 2]),
    /// Primary pointer button pressed at logical coordinates `[x, y]`.
    PointerDown([f32; 2]),
    /// Primary pointer button released at logical coordinates `[x, y]`.
    PointerUp([f32; 2]),
    /// Pointer left the window or surface.
    PointerLeave,
    /// Secondary/context-menu click at logical coordinates `[x, y]`.
    ContextMenu([f32; 2]),
    /// Mouse wheel or trackpad scroll event.
    Scroll {
        /// Pointer location in logical coordinates `[x, y]`.
        position: [f32; 2],
        /// Scroll offset delta `[dx, dy]` in logical pixels.
        delta: [f32; 2],
    },
    /// Key press or release event.
    Key {
        /// Logical key identifier.
        key: Key,
        /// `true` on press, `false` on release.
        pressed: bool,
        /// `true` for OS key repeat.
        repeat: bool,
        /// Active modifier keys.
        modifiers: KeyModifiers,
    },
    /// Committed UTF-8 text input for the focused text field.
    Text(String),
    /// Active IME composition preedit string.
    Preedit(String),
    /// Plain-text clipboard paste into the focused field.
    Paste(String),
    /// Clipboard paste targeted at a specific element (used after async clipboard fetch).
    PasteTo {
        /// Target text input element ID.
        target: ElementId,
        /// Pasted UTF-8 text.
        text: String,
    },
    /// Window or surface gained focus.
    FocusGained,
    /// Structured IME update combining surrounding deletion, commit, and preedit text.
    Ime {
        /// Optional `(before, after)` byte counts to delete around the caret.
        delete: Option<(u32, u32)>,
        /// Optional committed text to insert.
        commit: Option<String>,
        /// Optional updated preedit string (`None` clears preedit).
        preedit: Option<String>,
    },
    /// Window or surface lost focus.
    FocusLost,
    /// Cancel any active pointer capture or drag gesture.
    Cancel,
}
/// Semantic application events emitted by [`Scene::event`] and [`Scene::advance`].
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    /// A button or control was activated.
    Activated(ElementId),
    /// A hyperlink (`element_id`, `target`) was activated.
    OpenLink(ElementId, String),
    /// Submitting an input failed validation (`element_id`, `reason`).
    ValidationFailed(ElementId, String),
    /// A checkbox or mixed checkbox changed state.
    CheckChanged(ElementId, CheckState),
    /// A toast expired and became hidden.
    ToastDismissed(ElementId),
    /// A tree item in a collection expanded or collapsed (`owner`, `item_id`, `expanded`).
    Expanded(ElementId, u64, bool),
    /// A table collection changed sort column (`owner`, `column_index`, `descending`).
    Sorted(ElementId, usize, bool),
    /// Keyboard navigation changed the focused cell in a table (`owner`, `item_id`, `column_index`).
    CellFocused(ElementId, u64, usize),
    /// The color picker value changed (`owner`, `color`, `committed`).
    ColorChanged(ElementId, Color, bool),
    /// An in-progress color picker change was cancelled (`owner`, `restored_color`).
    ColorCancelled(ElementId, Color),
    /// Pagination changed to the zero-based `page` index (`owner`, `page`).
    PageChanged(ElementId, usize),
    /// A collection item was activated via Enter or click-to-activate (`owner`, `item_id`).
    ItemActivated(ElementId, u64),
    /// A toggle switch or disclosure changed state (`element_id`, `active`).
    Toggled(ElementId, bool),
    /// Selection changed within a group, dropdown, menu, or collection (`owner`, `selected_id`).
    Selected(ElementId, u64),
    /// A slider moved interactively without committing (`element_id`, `value`).
    ValueChanged(ElementId, f64),
    /// A slider or splitter committed its value (`element_id`, `value`).
    ValueCommitted(ElementId, f64),
    /// A [`Widget::Draggable`] gesture began (`element_id`).
    DragStarted(ElementId),
    /// A [`Widget::Draggable`] gesture moved (`element_id`, `[dx, dy]`).
    DragMoved(ElementId, [f32; 2]),
    /// A [`Widget::Draggable`] gesture completed (`element_id`, `[dx, dy]`).
    DragFinished(ElementId, [f32; 2]),
    /// A configured element drag source crossed its activation threshold.
    DragBegan {
        /// Source element ID.
        source: ElementId,
        /// Application payload ID carried by the drag source.
        payload: u64,
    },
    /// The compatible drop target under an active drag changed.
    DragOver {
        /// Source element ID.
        source: ElementId,
        /// Current compatible drop target under the pointer, or `None`.
        target: Option<ElementId>,
    },
    /// Release completed a drag. `target` is `None` outside compatible regions.
    Drop {
        /// Source element ID.
        source: ElementId,
        /// Application payload ID carried by the drag source.
        payload: u64,
        /// Drop target element ID, or `None` if released over empty/incompatible space.
        target: Option<ElementId>,
        /// Release pointer position in logical scene coordinates.
        position: [f32; 2],
    },
    /// An in-progress interaction was cancelled (`element_id`).
    Cancelled(ElementId),
    /// Text in an input or combo box changed (`element_id`, `text`).
    TextChanged(ElementId, String),
    /// An input field submitted its text (`element_id`, `text`).
    Submitted(ElementId, String),
    /// A popup closed (`popup_id`).
    PopupClosed(ElementId),
    /// The user triggered Copy inside a text field with selected text.
    Copy(String),
    /// A cut carries both the clipboard payload and the resulting field value.
    Cut {
        /// Text input element ID.
        id: ElementId,
        /// Text placed on the clipboard.
        copied: String,
        /// Resulting field value after removing the selection.
        text: String,
    },
    /// The user triggered Paste inside `element_id`; the host should reply with [`Input::PasteTo`].
    RequestPaste(ElementId),
}
/// Outcome returned by [`Scene::event`] after processing one [`Input`].
#[non_exhaustive]
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EventResult {
    /// Whether the scene requires repainting.
    pub redraw: bool,
    /// Optional semantic [`Action`] produced by the input.
    pub action: Option<Action>,
    /// Whether the scene consumed the input event rather than leaving it unhandled.
    pub handled: bool,
}

impl Scene {
    /// Focus an eligible control in the current modal scope, or clear focus.
    pub fn set_focus(&mut self, target: Option<ElementId>) -> Result<(), UiError> {
        if let Some(id) = target
            && !self.indices.get(&id).is_some_and(|i| {
                self.eligible(*i)
                    && self.focusable(*i)
                    && self.modal_root().is_none_or(|root| self.within(*i, root))
            })
        {
            return Err(UiError::MissingElement(id));
        }
        let previous_styles = self
            .stylesheet
            .interaction_affects_layout()
            .then(|| self.interaction_style_snapshot());
        if let Some(id) = target {
            self.select_group_item(self.indices[&id]);
        }
        if self.focus != target {
            self.cancel_capture();
            self.key_pressed = None;
            self.focus = target;
            self.reveal_focus();
            self.paint_dirty = true;
        }
        self.clear_style_cache();
        if let Some(previous_styles) = previous_styles {
            self.finish_interaction_style_change(previous_styles);
        } else {
            self.paint_dirty = true;
        }
        Ok(())
    }
    /// Dispatch a logical input event to the scene and return whether a redraw or [`Action`] resulted.
    pub fn event(&mut self, input: Input) -> EventResult {
        let preserves_styles = matches!(&input, Input::Scroll { .. });
        let interaction_may_change = self.interaction_styles_may_change(&input);
        // Snapshot style-relevant state so only affected subtrees lose cached styles.
        // Motion that keeps the hover target and drives no capture or drag changes none.
        let quiet_motion = matches!(input, Input::PointerMove(_)) && !interaction_may_change;
        let style_keys = (!preserves_styles && !quiet_motion).then(|| self.style_keys());
        let previous_styles = (interaction_may_change
            && self.stylesheet.interaction_affects_layout())
        .then(|| self.interaction_style_snapshot());
        let focus_visible = match &input {
            Input::Key { pressed: true, .. } => Some(true),
            Input::PointerDown(_) => Some(false),
            _ => None,
        };
        if let Some(visible) = focus_visible
            && self.focus_visible != visible
        {
            self.focus_visible = visible;
            self.paint_dirty = true;
        }
        let (action, handled) = match input {
            Input::ContextMenu(p) => (None, self.context_at(p)),
            Input::PointerMove(p) => (self.motion(p), true),
            Input::PointerDown(p) => (self.press(p), true),
            Input::PointerUp(p) => (self.release(p), true),
            Input::PointerLeave => {
                self.pointer_inside = false;
                if self.hover.take().is_some() {
                    self.paint_dirty = true;
                }
                (None, true)
            }
            Input::Scroll { position, delta } => {
                if position.iter().all(|v| v.is_finite()) {
                    self.pointer = position;
                    self.pointer_inside = true;
                }
                self.scroll_at(position, if delta[1] != 0.0 { delta[1] } else { delta[0] })
            }
            Input::Key {
                key,
                pressed,
                repeat,
                modifiers,
            } => self.key(key, pressed, repeat, modifiers),
            Input::Text(text) | Input::Paste(text) => {
                if self.surface_focused {
                    let action = self.insert_text(&text);
                    let handled = action.is_some();
                    (action, handled)
                } else {
                    (None, false)
                }
            }
            Input::PasteTo { target, text } => {
                if self.surface_focused && self.focus == Some(target) {
                    let action = self.insert_text(&text);
                    let handled = action.is_some();
                    (action, handled)
                } else {
                    (None, false)
                }
            }
            Input::Preedit(text) => {
                let mut handled = false;
                if let Some(id) = self.focus
                    && let Widget::TextInput(edit) | Widget::ComboBox { edit, .. } =
                        &mut self.nodes[self.indices[&id]].element.widget
                    && edit.set_preedit(&text).is_ok()
                {
                    self.paint_dirty = true;
                    handled = true;
                }
                (None, handled)
            }
            Input::FocusGained => {
                self.surface_focused = true;
                self.paint_dirty = true;
                (None, true)
            }
            Input::Ime {
                delete,
                commit,
                preedit,
            } => {
                if let Some(id) = self.focus
                    && self.surface_focused
                    && let Widget::TextInput(edit) | Widget::ComboBox { edit, .. } =
                        &mut self.nodes[self.indices[&id]].element.widget
                {
                    let mut changed = false;
                    if let Some((before, after)) = delete {
                        changed |= edit.delete_surrounding(before, after);
                    }
                    if let Some(text) = commit {
                        changed |= edit.insert(&text);
                    }
                    if let Some(text) = preedit {
                        let _ = edit.set_preedit(&text);
                    }
                    let value = edit.text().to_owned();
                    self.paint_dirty = true;
                    if changed {
                        self.invalidate_layout();
                        (Some(Action::TextChanged(id, value)), true)
                    } else {
                        (None, true)
                    }
                } else {
                    (None, false)
                }
            }
            event @ (Input::FocusLost | Input::Cancel) => {
                if matches!(event, Input::FocusLost) {
                    self.surface_focused = false;
                }
                if let Some(id) = self.focus
                    && let Widget::TextInput(edit) | Widget::ComboBox { edit, .. } =
                        &mut self.nodes[self.indices[&id]].element.widget
                {
                    let _ = edit.set_preedit("");
                }

                let cancelled = self.cancel_capture();
                self.key_pressed = None;
                self.menu = None;
                self.hover = None;
                self.last_click = None;
                self.paint_dirty = true;
                (cancelled.map(Action::Cancelled), true)
            }
        };
        let action = action
            .as_ref()
            .and_then(|action| self.color_action(action))
            .or(action);
        match &action {
            Some(Action::TextChanged(id, _)) | Some(Action::Cut { id, .. }) => {
                self.refresh_combo(*id)
            }
            _ => {}
        }
        if let Some(keys) = style_keys {
            self.invalidate_changed_styles(&keys);
        }
        if let Some(previous_styles) = previous_styles {
            self.finish_interaction_style_change(previous_styles);
        } else if interaction_may_change {
            self.paint_dirty = true;
        }
        EventResult {
            redraw: self.needs_frame(),
            action,
            handled,
        }
    }
    pub(super) fn top_node(&self, p: [f32; 2]) -> Option<usize> {
        let scope = self.modal_root();
        self.order.iter().rev().copied().find(|i| {
            let n = &self.nodes[*i];
            self.visible(*i)
                && scope.is_none_or(|r| self.within(*i, r))
                && contains(n.bounds, p)
                && n.clip.is_some_and(|c| contains(c, p))
        })
    }
    /// Return the topmost eligible focusable [`ElementId`] at logical coordinates `p`.
    pub fn hit_test(&self, p: [f32; 2]) -> Option<ElementId> {
        let mut i = self.top_node(p)?;
        loop {
            if !self.eligible(i) {
                return None;
            }
            let node = &self.nodes[i];
            if self.focusable(i) {
                return Some(node.element.id);
            }
            i = node.parent?;
        }
    }
    /// Content can move under a still pointer (scrolling, reflow). Re-resolve hover
    /// against the new layout so highlights and tooltips follow the pointer.
    pub(super) fn refresh_hover_after_layout(&mut self) {
        if !self.pointer_inside
            || self.menu.is_some()
            || self.capture.is_some()
            || self.drag.is_some()
        {
            return;
        }
        let next = self.hit_test(self.pointer);
        if next == self.hover {
            return;
        }
        let changed = [self.hover, next]
            .into_iter()
            .flatten()
            .filter_map(|id| self.indices.get(&id).copied())
            .collect();
        self.hover = next;
        self.paint_dirty = true;
        if self.stylesheet.interaction_affects_layout() {
            self.invalidate_layout();
        } else {
            self.invalidate_styles_below(changed);
        }
    }
    fn update_hover(&mut self, p: [f32; 2]) {
        let next = self.hit_test(p);
        if next != self.hover {
            self.hover = next;
            self.paint_dirty = true;
        }
    }
    fn motion(&mut self, p: [f32; 2]) -> Option<Action> {
        if p.iter().any(|v| !v.is_finite()) {
            return None;
        }
        let previous_pointer = self.pointer;
        self.pointer = p;
        self.pointer_inside = true;
        if previous_pointer != p
            && self.stylesheet.has_any_part_hover()
            && [previous_pointer, p]
                .into_iter()
                .filter_map(|position| self.top_node(position))
                .any(|mut i| {
                    loop {
                        let parts: &[&str] = match &self.nodes[i].element.widget {
                            Widget::Checkbox { .. } | Widget::MixedCheckbox { .. } => {
                                &["checkbox-indicator", "checkbox-mark"]
                            }
                            Widget::Toggle { .. } => &["switch-track", "switch-thumb"],
                            Widget::Slider(_) => &["slider-track", "slider-fill", "slider-thumb"],
                            Widget::Progress { .. } => &["progress-track", "progress-fill"],
                            Widget::Spinner => &["spinner-dot"],
                            Widget::TextInput(_) | Widget::ComboBox { .. } => {
                                &["text-selection", "text-caret"]
                            }
                            Widget::Scroll => &["scrollbar-thumb"],
                            _ => &[],
                        };
                        if parts
                            .iter()
                            .any(|part| self.stylesheet.has_part_hover(part))
                        {
                            break true;
                        }
                        match self.nodes[i].parent {
                            Some(parent) => i = parent,
                            None => break false,
                        }
                    }
                })
        {
            self.paint_dirty = true;
        }
        if previous_pointer != p
            && self
                .hover
                .and_then(|id| self.indices.get(&id))
                .is_some_and(|i| matches!(self.nodes[*i].element.widget, Widget::Collection(_)))
            && self.stylesheet.has_collection_part_hover()
        {
            self.paint_dirty = true;
        }
        if previous_pointer != p
            && self.menu.as_ref().is_some_and(|menu| {
                contains(menu.bounds, previous_pointer) || contains(menu.bounds, p)
            })
            && self.stylesheet.has_menu_part_hover()
        {
            self.paint_dirty = true;
        }
        if let Some(menu) = &self.menu
            && contains(menu.bounds, p)
        {
            let next = self.menu_item_at(p);
            if self.menu.as_ref().unwrap().highlighted != next {
                self.menu.as_mut().unwrap().highlighted = next;
                self.paint_dirty = true;
            }
            return None;
        }
        self.update_hover(p);
        let mut capture = self.capture?;
        let i = self.indices[&capture.id];
        if self.nodes[i].element.drag_source.is_some() {
            return self.drag_motion(p, &mut capture);
        }
        match &self.nodes[i].element.widget {
            Widget::Slider(_) | Widget::Splitter(_) => {
                self.move_slider(capture.id, p, capture.offset[0])
            }
            Widget::Draggable(_) => {
                let delta = [p[0] - capture.origin[0], p[1] - capture.origin[1]];
                if !capture.started && delta[0].hypot(delta[1]) < 4.0 {
                    return None;
                }
                let started = !capture.started;
                capture.started = true;
                self.capture = Some(capture);
                let offset = [capture.offset[0] + delta[0], capture.offset[1] + delta[1]];
                self.nodes[i].element.layout.offset = offset;
                self.invalidate_positions();
                Some(if started {
                    Action::DragStarted(capture.id)
                } else {
                    Action::DragMoved(capture.id, offset)
                })
            }
            Widget::TextInput(_) | Widget::ComboBox { .. } => {
                let keep_multi_click =
                    self.last_click
                        .is_some_and(|(click_id, click_p, _, count)| {
                            click_id == capture.id
                                && count > 1
                                && (p[0] - click_p[0]).hypot(p[1] - click_p[1]) < 4.0
                        });
                if keep_multi_click {
                    return None;
                }
                let layout = self.effective_layout(i);
                let x = p[0] - control_content(self.nodes[i].bounds, layout).x
                    + self.nodes[i].text_offset;
                let byte = self.nodes[i].text.hit_at(x, self.input_hit_y(i, p[1]));
                if let Widget::TextInput(edit) | Widget::ComboBox { edit, .. } =
                    &mut self.nodes[i].element.widget
                {
                    edit.place(byte, true);
                }
                self.paint_dirty = true;
                None
            }
            _ => None,
        }
    }
    fn press(&mut self, p: [f32; 2]) -> Option<Action> {
        if p.iter().any(|v| !v.is_finite()) || self.capture.is_some() {
            return None;
        }
        self.pointer = p;
        self.pointer_inside = true;
        if let Some(menu) = &self.menu {
            if contains(menu.bounds, p) {
                // Menu activation is deferred to release on the same selectable row.
                let hit = self.menu_item_at(p);
                self.menu.as_mut().unwrap().highlighted = hit;
                self.menu.as_mut().unwrap().pressed = hit;
                self.key_pressed = hit.map(|_| self.menu.as_ref().unwrap().owner);
                self.paint_dirty = true;
                return None;
            }
            let owner = menu.owner;
            self.menu = None;
            self.paint_dirty = true;
            if self.bounds(owner).is_some_and(|b| contains(b, p)) {
                return None;
            }
            return None; // The dismissal press must not click through to underlying content.
        }
        if let Some((popup, _)) = self.scopes.last().copied()
            && !contains(self.nodes[self.indices[&popup]].bounds, p)
        {
            self.close_popup();
            return Some(Action::PopupClosed(popup));
        }
        self.update_hover(p);
        let Some(id) = self.hover else {
            if let Some((popup, _)) = self.scopes.last().copied()
                && !contains(self.nodes[self.indices[&popup]].bounds, p)
            {
                self.close_popup();
                return Some(Action::PopupClosed(popup));
            }
            self.focus = None;
            self.paint_dirty = true;
            return None;
        };
        self.focus = Some(id);
        let i = self.indices[&id];
        let mut capture = Capture {
            id,
            origin: p,
            offset: self.nodes[i].element.layout.offset,
            value: 0.0,
            started: false,
        };
        let action = match &self.nodes[i].element.widget {
            Widget::Splitter(slider) => {
                capture.value = slider.value();
                capture.offset[0] = 0.0;
                self.move_slider(id, p, 0.0)
            }
            Widget::Slider(slider) => {
                capture.value = slider.value();
                let fraction = slider.fraction();
                let vertical = slider.orientation == Orientation::Vertical;
                let b = control_content(self.nodes[i].bounds, self.effective_layout(i));
                let center = if vertical {
                    b.y + (1.0 - fraction) * b.height
                } else {
                    b.x + fraction * b.width
                };
                let pointer = if vertical { p[1] } else { p[0] };
                capture.offset = [
                    if (pointer - center).abs() <= 9.0 {
                        pointer - center
                    } else {
                        0.0
                    },
                    0.0,
                ];
                self.move_slider(id, p, capture.offset[0])
            }
            Widget::TextInput(_) | Widget::ComboBox { .. } => {
                let now = self.clock;
                let count = match self.last_click {
                    Some((prev_id, prev_p, prev_t, prev_count))
                        if prev_id == id
                            && now > prev_t
                            && now.saturating_sub(prev_t)
                                <= std::time::Duration::from_millis(400)
                            && (p[0] - prev_p[0]).hypot(p[1] - prev_p[1]) <= 6.0 =>
                    {
                        (prev_count % 3) + 1
                    }
                    _ => 1,
                };
                self.last_click = Some((id, p, now, count));
                let layout = self.effective_layout(i);
                let byte = self.nodes[i].text.hit_at(
                    p[0] - control_content(self.nodes[i].bounds, layout).x
                        + self.nodes[i].text_offset,
                    self.input_hit_y(i, p[1]),
                );
                if let Widget::TextInput(edit) | Widget::ComboBox { edit, .. } =
                    &mut self.nodes[i].element.widget
                {
                    match count {
                        2 => edit.select_word_at(byte),
                        3 => edit.select_all(),
                        _ => edit.place(byte, false),
                    }
                }
                None
            }
            _ => {
                self.last_click = None;
                None
            }
        };
        self.capture = Some(capture);
        self.paint_dirty = true;
        action
    }
    fn release(&mut self, p: [f32; 2]) -> Option<Action> {
        if let Some(menu) = &self.menu {
            let owner = menu.owner;
            let pressed = self.key_pressed.take() == Some(owner);
            let hit = self.menu_item_at(p);
            if pressed
                && hit == self.menu.as_ref().and_then(|m| m.pressed)
                && let Some(index) = hit
            {
                return self.choose_menu(index);
            }
            return None;
        }
        let capture = self.capture?;
        let source_has_drag = self
            .indices
            .get(&capture.id)
            .is_some_and(|i| self.nodes[*i].element.drag_source.is_some());
        let update = if source_has_drag && self.drag.is_none() {
            // A release without an intervening move is a click, not a drag.
            // Do not start a gesture and discard its DragBegan action.
            None
        } else {
            self.motion(p)
        };
        self.capture = None;
        if let Some(drop) = self.drag_release(p) {
            return Some(drop);
        }
        self.paint_dirty = true;
        let i = self.indices[&capture.id];
        match &self.nodes[i].element.widget {
            Widget::Slider(slider) | Widget::Splitter(slider) => {
                Some(Action::ValueCommitted(capture.id, slider.value()))
            }
            Widget::Draggable(_) => {
                if capture.started || matches!(update, Some(Action::DragStarted(_))) {
                    Some(Action::DragFinished(
                        capture.id,
                        self.nodes[i].element.layout.offset,
                    ))
                } else {
                    None
                }
            }
            Widget::Pagination { .. } if self.hover == Some(capture.id) => {
                self.pagination_click(i, p)
            }
            Widget::Collection(_) if self.hover == Some(capture.id) => self.collection_click(i, p),
            Widget::TextInput(_) | Widget::ComboBox { .. } => None,
            _ if self.hit_test(p) == Some(capture.id) => self.activate(capture.id),
            _ => None,
        }
    }
    fn activate(&mut self, id: ElementId) -> Option<Action> {
        let i = self.indices[&id];
        self.paint_dirty = true;
        if let Some(action) = self.toggle_disclosure(i) {
            return Some(action);
        }
        if let Some(action) = self.select_group_item(i) {
            return Some(action);
        }
        match &mut self.nodes[i].element.widget {
            Widget::Link { target, .. } => Some(Action::OpenLink(id, target.clone())),
            Widget::MixedCheckbox { state, .. } => {
                *state = match state {
                    CheckState::Checked => CheckState::Unchecked,
                    _ => CheckState::Checked,
                };
                Some(Action::CheckChanged(id, *state))
            }
            Widget::Toggle { checked, .. } | Widget::Checkbox { checked, .. } => {
                *checked = !*checked;
                Some(Action::Toggled(id, *checked))
            }
            Widget::Selectable { selected, .. } => {
                *selected = true;
                Some(Action::Activated(id))
            }
            Widget::Dropdown {
                items, selected, ..
            } => {
                let highlighted=items.iter().position(|item|matches!(item,MenuItem::Option{id,enabled:true,..} if Some(*id)==*selected))
                    .or_else(||items.iter().position(MenuItem::selectable));
                self.menu = Some(MenuState {
                    anchor: None,
                    owner: id,
                    highlighted,
                    pressed: None,
                    scroll: 0.0,
                    bounds: Rect::default(),
                    content_width: 0.0,
                });
                self.update_menu_bounds();
                self.reveal_menu();
                None
            }
            Widget::Menu { items, .. } => {
                let highlighted = items.iter().position(MenuItem::selectable);
                self.menu = Some(MenuState {
                    anchor: None,
                    owner: id,
                    highlighted,
                    pressed: None,
                    scroll: 0.0,
                    bounds: Rect::default(),
                    content_width: 0.0,
                });
                self.update_menu_bounds();
                None
            }
            _ => Some(Action::Activated(id)),
        }
    }
    fn move_slider(&mut self, id: ElementId, p: [f32; 2], offset: f32) -> Option<Action> {
        let i = self.indices[&id];
        let splitter = matches!(self.nodes[i].element.widget, Widget::Splitter(_));
        let layout = self.effective_layout(i);
        let b = if splitter {
            let parent = self.nodes[i].parent?;
            self.effective_layout(parent)
                .insets()
                .apply(self.nodes[parent].bounds)
        } else {
            control_content(self.nodes[i].bounds, layout)
        };
        if let Widget::Slider(slider) | Widget::Splitter(slider) = &mut self.nodes[i].element.widget
        {
            let fraction = if slider.orientation == Orientation::Vertical {
                1.0 - (p[1] - offset - b.y) / b.height.max(1.0)
            } else {
                (p[0] - offset - b.x) / b.width.max(1.0)
            };
            if slider.set_fraction(fraction) {
                if splitter {
                    self.layout_dirty = true;
                }
                self.paint_dirty = true;
                return Some(Action::ValueChanged(id, slider.value()));
            }
        }
        None
    }
    fn scroll_at(&mut self, p: [f32; 2], delta: f32) -> (Option<Action>, bool) {
        if !delta.is_finite() {
            return (None, false);
        }
        if let Some(menu) = &self.menu
            && contains(menu.bounds, p)
        {
            let total = self.menu_total();
            let m = self.menu.as_mut().unwrap();
            let next = (m.scroll + delta).clamp(0.0, (total - m.bounds.height).max(0.0));
            if m.scroll != next {
                m.scroll = next;
                self.paint_dirty = true;
            }
            return (None, true);
        }
        if self.menu.is_some() || self.capture.is_some() {
            return (None, true);
        }
        if let Some(id) = self.hit_test(p) {
            let i = self.indices[&id];
            if let Widget::Slider(slider) | Widget::Splitter(slider) =
                &mut self.nodes[i].element.widget
                && let Some(changed) = slider.scroll_by(delta)
            {
                if changed {
                    self.paint_dirty = true;
                    return (Some(Action::ValueCommitted(id, slider.value())), true);
                }
                return (None, true); // An opted-in slider owns scrolling even at an endpoint.
            }
        }
        let mut current = self.top_node(p);
        while let Some(i) = current {
            if !self.eligible(i) {
                current = self.nodes[i].parent;
                continue;
            }
            let layout = self.effective_layout(i);
            let n = &mut self.nodes[i];
            if matches!(&n.element.widget, Widget::TextInput(edit) if edit.mode() == InputMode::Multiline)
            {
                let area_h = label_content(n.bounds, layout).height;
                let max_scroll = (n.text.size[1] - area_h).max(0.0);
                let next = (n.text_scroll_y + delta).clamp(0.0, max_scroll);
                if next != n.text_scroll_y {
                    n.text_scroll_y = next;
                    self.paint_dirty = true;
                    return (None, true);
                }
            }
            if matches!(n.element.widget, Widget::Scroll | Widget::Collection(_)) {
                let next = (n.scroll + delta).clamp(0.0, n.scroll_max);
                if next != n.scroll {
                    n.scroll = next;
                    self.invalidate_positions();
                    return (None, true);
                }
            }
            current = self.nodes[i].parent;
        }
        (None, false)
    }

    pub(super) fn cancel_capture(&mut self) -> Option<ElementId> {
        self.drag = None;
        let c = self.capture.take()?;
        let i = *self.indices.get(&c.id)?;
        match &mut self.nodes[i].element.widget {
            Widget::Slider(s) | Widget::Splitter(s) => {
                s.set(c.value);
                self.layout_dirty = true;
            }
            Widget::Draggable(_) => {
                self.nodes[i].element.layout.offset = c.offset;
                self.layout_dirty = true;
            }
            _ => {}
        }
        self.paint_dirty = true;
        Some(c.id)
    }
    fn key(
        &mut self,
        key: Key,
        pressed: bool,
        repeat: bool,
        modifiers: KeyModifiers,
    ) -> (Option<Action>, bool) {
        if repeat
            && (matches!(key, Key::Enter | Key::Space)
                || (modifiers.primary()
                    && !modifiers.alt
                    && matches!(key, Key::Character('a' | 'c' | 'x' | 'v' | 'z' | 'y'))))
        {
            return (None, self.focus.is_some() || self.menu.is_some());
        }
        if !pressed {
            if matches!(key, Key::Space | Key::Enter)
                && let Some(id) = self.key_pressed.take()
            {
                self.paint_dirty = true;
                if self.focus == Some(id) {
                    return (self.activate(id), true);
                }
                return (None, true);
            }
            return (None, false);
        }
        if key == Key::ContextMenu || (key == Key::F10 && modifiers.shift) {
            if let Some(id) = self.focus {
                let b = self.nodes[self.indices[&id]].bounds;
                let opened = self.open_context_menu(id, [b.x, b.y + b.height]).is_ok();
                return (None, opened);
            }
            return (None, false);
        }
        if key == Key::Escape {
            if repeat {
                return (None, false);
            }
            let drag_capture = self.drag.is_some()
                || self.capture.is_some_and(|capture| {
                    self.indices
                        .get(&capture.id)
                        .is_some_and(|i| self.nodes[*i].element.drag_source.is_some())
                });
            if drag_capture && let Some(id) = self.cancel_capture() {
                return (Some(Action::Cancelled(id)), true);
            }
            if let Some(id) = self.focus
                && let Widget::TextInput(edit) | Widget::ComboBox { edit, .. } =
                    &mut self.nodes[self.indices[&id]].element.widget
                && edit.mode() == InputMode::Search
                && !edit.text().is_empty()
            {
                edit.select_all();
                edit.insert("");
                self.invalidate_layout();
                return (Some(Action::TextChanged(id, String::new())), true);
            }
            if let Some(id) = self.cancel_capture() {
                return (Some(Action::Cancelled(id)), true);
            }
            if self.menu.take().is_some() {
                self.paint_dirty = true;
                return (None, true);
            }
            return match self.close_popup() {
                Some(id) => (Some(Action::PopupClosed(id)), true),
                None => (None, false),
            };
        }
        if self.menu.is_some() {
            if matches!(key, Key::Up | Key::Down | Key::Home | Key::End) {
                self.navigate_menu(key);
                return (None, true);
            }
            if key == Key::Enter
                && let Some(index) = self.menu.as_ref().and_then(|m| m.highlighted)
            {
                return (self.choose_menu(index), true);
            }
            let editable = self.menu.as_ref().is_some_and(|m| {
                matches!(
                    self.nodes[self.indices[&m.owner]].element.widget,
                    Widget::ComboBox { .. }
                )
            });
            if key == Key::Tab {
                self.menu = None;
            } else if !editable {
                return (None, !modifiers.primary());
            }
        }
        if key == Key::Tab && !modifiers.control && !modifiers.alt && !modifiers.logo {
            self.key_pressed = None;
            let candidates = self.focus_candidates(None);
            if !candidates.is_empty() {
                let next = match self
                    .focus
                    .and_then(|id| candidates.iter().position(|x| *x == id))
                {
                    Some(i) if modifiers.shift => (i + candidates.len() - 1) % candidates.len(),
                    Some(i) => (i + 1) % candidates.len(),
                    None if modifiers.shift => candidates.len() - 1,
                    None => 0,
                };
                self.focus = Some(candidates[next]);
                self.reveal_focus();
                self.paint_dirty = true;
                return (None, true);
            }
            return (None, false);
        }
        let Some(id) = self.focus else {
            return (None, false);
        };
        let i = self.indices[&id];
        if !self.eligible(i) {
            return (None, false);
        }
        if let Some(action) = self.pagination_key(i, key) {
            return (action, true);
        }
        if key == Key::Down
            && let Some(target) = self.nodes[i].element.command_target
        {
            if self.set_focus(Some(target)).is_ok() {
                self.paint_dirty = true;
            }
            return (None, true);
        }
        if let Some(action) = self.collection_key(i, key, modifiers) {
            return (action, true);
        }
        if let Some(action) = self.group_key(i, key) {
            return (action, true);
        }
        if matches!(key, Key::Down | Key::Up) && self.open_combo(i) {
            return (None, true);
        }
        if matches!(
            self.nodes[i].element.widget,
            Widget::TextInput(_) | Widget::ComboBox { .. }
        ) {
            return self.edit_key(id, key, modifiers);
        }
        if let Widget::Slider(slider) | Widget::Splitter(slider) = &mut self.nodes[i].element.widget
        {
            let handled = matches!(
                key,
                Key::Left | Key::Down | Key::Right | Key::Up | Key::Home | Key::End
            );
            let changed = match key {
                Key::Left | Key::Down => slider.increment(-1.0),
                Key::Right | Key::Up => slider.increment(1.0),
                Key::Home => slider.set_fraction(0.0),
                Key::End => slider.set_fraction(1.0),
                _ => false,
            };
            if changed {
                let value = slider.value();
                self.layout_dirty = true;
                self.paint_dirty = true;
                return (Some(Action::ValueCommitted(id, value)), true);
            }
            if handled {
                return (None, true);
            }
        }
        if matches!(key, Key::Space | Key::Enter)
            && !repeat
            && !modifiers.primary()
            && !modifiers.alt
        {
            self.key_pressed = Some(id);
            self.paint_dirty = true;
            return (None, true);
        } else if matches!(key, Key::Left | Key::Right | Key::Up | Key::Down)
            && !modifiers.primary()
            && !modifiers.alt
        {
            self.directional_focus(key);
            return (None, true);
        }
        (None, false)
    }
    fn directional_focus(&mut self, key: Key) {
        let Some(id) = self.focus else {
            return;
        };
        let current = self.nodes[self.indices[&id]].bounds;
        let center = [
            current.x + current.width / 2.0,
            current.y + current.height / 2.0,
        ];
        let next = self
            .focus_candidates(None)
            .into_iter()
            .filter(|candidate| *candidate != id)
            .filter_map(|id| {
                let b = self.nodes[self.indices[&id]].bounds;
                let dx = b.x + b.width / 2.0 - center[0];
                let dy = b.y + b.height / 2.0 - center[1];
                let (forward, side) = match key {
                    Key::Left => (-dx, dy),
                    Key::Right => (dx, dy),
                    Key::Up => (-dy, dx),
                    _ => (dy, dx),
                };
                (forward > 0.5).then_some((id, forward + side.abs() * 3.0))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(id, _)| id);
        if let Some(id) = next {
            self.focus = Some(id);
            self.key_pressed = None;
            self.reveal_focus();
            self.paint_dirty = true;
        }
    }
    pub(super) fn reveal_focus(&mut self) {
        let Some(id) = self.focus else {
            return;
        };
        let i = self.indices[&id];
        let b = self.nodes[i].bounds;
        let mut parent = self.nodes[i].parent;
        while let Some(p) = parent {
            if matches!(self.nodes[p].element.widget, Widget::Scroll) {
                let area = self.nodes[p]
                    .element
                    .layout
                    .insets()
                    .apply(self.nodes[p].bounds);
                let delta = if b.y < area.y {
                    b.y - area.y
                } else if b.y + b.height > area.y + area.height {
                    b.y + b.height - area.y - area.height
                } else {
                    0.0
                };
                self.nodes[p].scroll =
                    (self.nodes[p].scroll + delta).clamp(0.0, self.nodes[p].scroll_max);
                self.invalidate_positions();
            }
            parent = self.nodes[p].parent;
        }
    }
    fn input_hit_y(&self, i: usize, y: f32) -> f32 {
        let n = &self.nodes[i];
        let layout = self.effective_layout(i);
        if matches!(&n.element.widget, Widget::TextInput(e) if e.mode() == InputMode::Multiline) {
            y - label_content(n.bounds, layout).y + n.text_scroll_y
        } else {
            0.0
        }
    }
    fn interaction_styles_may_change(&self, input: &Input) -> bool {
        match input {
            Input::PointerMove(position) => {
                self.hit_test(*position) != self.hover
                    || self.drag.is_some()
                    || self.capture.is_some_and(|capture| {
                        self.indices
                            .get(&capture.id)
                            .is_some_and(|i| self.nodes[*i].element.drag_source.is_some())
                    })
            }
            Input::PointerDown(_) | Input::ContextMenu(_) => true,
            Input::PointerUp(_) => self.capture.is_some() || self.key_pressed.is_some(),
            Input::PointerLeave => self.hover.is_some(),
            Input::Key { key, .. } => matches!(
                key,
                Key::Tab
                    | Key::Enter
                    | Key::Space
                    | Key::Left
                    | Key::Right
                    | Key::Up
                    | Key::Down
                    | Key::Home
                    | Key::End
                    | Key::Escape
            ),
            Input::FocusGained => !self.surface_focused,
            Input::FocusLost => {
                self.surface_focused || self.hover.is_some() || self.capture.is_some()
            }
            Input::Cancel => {
                self.hover.is_some() || self.capture.is_some() || self.key_pressed.is_some()
            }
            _ => false,
        }
    }
    fn insert_text(&mut self, text: &str) -> Option<Action> {
        let id = self.focus?;
        let i = self.indices[&id];
        if let Widget::TextInput(edit) | Widget::ComboBox { edit, .. } =
            &mut self.nodes[i].element.widget
            && edit.insert(text)
        {
            let value = edit.text().to_owned();
            self.invalidate_layout();
            return Some(Action::TextChanged(id, value));
        }
        None
    }
    fn edit_key(&mut self, id: ElementId, key: Key, m: KeyModifiers) -> (Option<Action>, bool) {
        let i = self.indices[&id];
        let metrics = self.nodes[i].text.clone();
        let page_area = label_content(self.nodes[i].bounds, self.effective_layout(i));
        let line_height = self
            .computed_style(id)
            .map_or(self.nodes[i].element.style.text.line_height, |s| {
                s.style.text.line_height
            });
        let (Widget::TextInput(edit) | Widget::ComboBox { edit, .. }) =
            &mut self.nodes[i].element.widget
        else {
            return (None, false);
        };
        let mut changed = false;
        let mut handled = true;
        let primary = m.primary() && !m.alt;
        let action = match key {
            Key::Character('a') if primary => {
                edit.select_all();
                None
            }
            Key::Character('c') if primary => (edit.mode() != InputMode::Password)
                .then(|| Action::Copy(edit.selected_text().to_owned())),
            Key::Character('x') if primary => {
                if edit.mode() == InputMode::Password {
                    None
                } else {
                    let copied = edit.selected_text().to_owned();
                    changed = edit.insert("");
                    changed.then(|| Action::Cut {
                        id,
                        copied,
                        text: edit.text().to_owned(),
                    })
                }
            }
            Key::Character('v') if primary => Some(Action::RequestPaste(id)),
            Key::Character('z') if primary && !m.shift => {
                changed = edit.undo();
                None
            }
            Key::Character('z') if primary && m.shift => {
                changed = edit.redo();
                None
            }
            Key::Character('y') if primary && !m.shift => {
                changed = edit.redo();
                None
            }
            Key::Left | Key::Right if primary => {
                edit.move_word(key == Key::Right, m.shift);
                None
            }
            Key::Left => {
                edit.move_cursor(false, m.shift);
                None
            }
            Key::Right => {
                edit.move_cursor(true, m.shift);
                None
            }
            Key::Home => {
                let target = if edit.mode() == InputMode::Multiline && !primary {
                    metrics
                        .caret(edit.cursor())
                        .and_then(|caret| {
                            metrics
                                .carets
                                .iter()
                                .filter(|c| c.y == caret.y)
                                .map(|c| c.byte)
                                .min()
                        })
                        .unwrap_or(0)
                } else {
                    0
                };
                edit.place(target, m.shift);
                None
            }
            Key::End => {
                let target = if edit.mode() == InputMode::Multiline && !primary {
                    metrics
                        .caret(edit.cursor())
                        .and_then(|caret| {
                            metrics
                                .carets
                                .iter()
                                .filter(|c| c.y == caret.y)
                                .map(|c| c.byte)
                                .max()
                        })
                        .unwrap_or(edit.text().len())
                } else {
                    edit.text().len()
                };
                edit.place(target, m.shift);
                None
            }
            Key::Backspace | Key::Delete if primary => {
                changed = edit.delete_word(key == Key::Delete);
                None
            }
            Key::Backspace => {
                changed = edit.delete(false);
                None
            }
            Key::Delete => {
                changed = edit.delete(true);
                None
            }
            Key::Up | Key::Down if matches!(edit.mode(), InputMode::Numeric { .. }) => {
                changed = edit.increment(if key == Key::Up { 1.0 } else { -1.0 });
                None
            }
            Key::Up | Key::Down if edit.mode() == InputMode::Multiline => {
                if let Some(caret) = metrics.caret(edit.cursor()) {
                    let y = caret.y
                        + if key == Key::Up {
                            -caret.height
                        } else {
                            caret.height
                        };
                    edit.place(metrics.hit_at(caret.x, y + caret.height * 0.5), m.shift);
                }
                None
            }
            Key::PageUp | Key::PageDown if edit.mode() == InputMode::Multiline => {
                let step = (page_area.height - line_height).max(line_height);
                if let Some(caret) = metrics.caret(edit.cursor()) {
                    let y = caret.y + if key == Key::PageUp { -step } else { step };
                    edit.place(metrics.hit_at(caret.x, y + caret.height * 0.5), m.shift);
                }
                None
            }
            Key::Enter if edit.mode() == InputMode::Multiline && !primary => {
                changed = edit.insert("\n");
                None
            }
            Key::Enter => match edit.validation_message() {
                Some(message) => Some(Action::ValidationFailed(id, message.into())),
                None => Some(Action::Submitted(id, edit.text().to_owned())),
            },
            Key::Space | Key::Character(_) if !primary && !m.alt && !m.logo => None,
            _ => {
                handled = false;
                None
            }
        };
        if !handled {
            return (None, false);
        }
        let text = changed.then(|| edit.text().to_owned());
        self.paint_dirty = true;
        if changed {
            self.invalidate_layout();
        }
        (
            action.or_else(|| text.map(|text| Action::TextChanged(id, text))),
            true,
        )
    }
    pub(super) fn update_menu_bounds(&mut self) {
        let total = self.menu_total();
        if let Some(m) = &mut self.menu {
            let anchor = self.nodes[self.indices[&m.owner]].bounds;
            let anchor = m
                .anchor
                .map_or(anchor, |p| Rect::new(p[0], p[1], 180.0, 0.0));
            // Show every row when the window allows it; scroll only when it doesn't.
            let h = total.min(self.viewport.height);
            let w = anchor
                .width
                .max(180.0)
                .max(m.content_width)
                .min(self.viewport.width);
            let y = if anchor.y + anchor.height + h <= self.viewport.height {
                anchor.y + anchor.height
            } else {
                (anchor.y - h).max(0.0)
            };
            m.bounds = Rect::new(
                anchor.x.clamp(0.0, (self.viewport.width - w).max(0.0)),
                y,
                w,
                h,
            );
            m.scroll = m.scroll.clamp(0.0, (total - h).max(0.0));
        }
    }
    pub(super) fn menu_total(&self) -> f32 {
        self.menu
            .as_ref()
            .and_then(|m| self.nodes[self.indices[&m.owner]].element.widget.menu())
            .map_or(0.0, |items| {
                items.iter().map(row_height).sum::<f32>() + 2.0 * MENU_INSET
            })
    }
    fn menu_item_at(&self, p: [f32; 2]) -> Option<usize> {
        let menu = self.menu.as_ref()?;
        if !contains(menu.bounds, p) {
            return None;
        }
        let mut y = menu.bounds.y + MENU_INSET - menu.scroll;
        for (i, item) in self.nodes[self.indices[&menu.owner]]
            .element
            .widget
            .menu()?
            .iter()
            .enumerate()
        {
            let h = row_height(item);
            if p[1] >= y && p[1] < y + h {
                return item.selectable().then_some(i);
            }
            y += h;
        }
        None
    }
    fn choose_menu(&mut self, index: usize) -> Option<Action> {
        let owner = self.menu.as_ref()?.owner;
        let i = self.indices[&owner];
        let MenuItem::Option {
            id,
            label,
            enabled: true,
            ..
        } = self.nodes[i].element.widget.menu()?.get(index)?
        else {
            return None;
        };
        let selected = *id;
        let selected_label = label.clone();
        // Keep the external option identity independent of row positions and separators.
        if let Widget::Dropdown {
            selected: value, ..
        } = &mut self.nodes[i].element.widget
        {
            *value = Some(selected);
        }
        if let Widget::ComboBox { edit, .. } = &mut self.nodes[i].element.widget {
            edit.select_all();
            edit.insert(&selected_label);
            self.invalidate_layout();
        }
        self.menu = None;
        self.key_pressed = None;
        self.paint_dirty = true;
        if self.nodes[i].element.style.text.wrap != crate::TextWrap::None {
            self.invalidate_layout();
        }
        Some(Action::Selected(owner, selected))
    }
    fn navigate_menu(&mut self, key: Key) {
        let m = self.menu.as_ref().unwrap();
        let items = self.nodes[self.indices[&m.owner]]
            .element
            .widget
            .menu()
            .unwrap();
        let eligible: Vec<_> = items
            .iter()
            .enumerate()
            .filter(|(_, i)| i.selectable())
            .map(|(i, _)| i)
            .collect();
        if eligible.is_empty() {
            return;
        }
        let at = m
            .highlighted
            .and_then(|i| eligible.iter().position(|x| *x == i))
            .unwrap_or(0);
        let next = match key {
            Key::Home => 0,
            Key::End => eligible.len() - 1,
            Key::Up => (at + eligible.len() - 1) % eligible.len(),
            _ => (at + 1) % eligible.len(),
        };
        self.menu.as_mut().unwrap().highlighted = Some(eligible[next]);
        self.reveal_menu();
        self.paint_dirty = true;
    }
    fn reveal_menu(&mut self) {
        let Some(m) = &self.menu else {
            return;
        };
        let Some(index) = m.highlighted else {
            return;
        };
        let items = self.nodes[self.indices[&m.owner]]
            .element
            .widget
            .menu()
            .unwrap();
        let top: f32 = MENU_INSET + items[..index].iter().map(row_height).sum::<f32>();
        let bottom = top + row_height(&items[index]);
        let m = self.menu.as_mut().unwrap();
        if top < m.scroll {
            m.scroll = top;
        } else if bottom > m.scroll + m.bounds.height {
            m.scroll = bottom - m.bounds.height;
        }
    }
}
/// Vertical padding above the first and below the last menu row.
pub(super) const MENU_INSET: f32 = 4.0;
pub(super) fn row_height(item: &MenuItem) -> f32 {
    if matches!(item, MenuItem::Separator) {
        10.0
    } else {
        32.0
    }
}
