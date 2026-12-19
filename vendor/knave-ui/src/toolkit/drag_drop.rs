//! Application drag-and-drop policies layered on the shared pointer capture.
//!
//! A drag source stores an opaque payload. While the pointer is down, the
//! scene resolves the nearest visible, enabled ancestor with a compatible drop
//! target. The source subtree is never its own target. Applications consume
//! `Action::DragBegan`, `Action::DragOver` and `Action::Drop` and own the state
//! change; the toolkit owns hit testing, cancellation and the drag ghost.

use super::*;
use crate::{Border, CornerRadii, DisplayCommand, ShapePaint, TextStyle, TextWrap, Transform2D};

#[derive(Clone, Debug, PartialEq)]
pub(super) struct DragState {
    pub source: ElementId,
    pub payload: u64,
    pub label: String,
    pub image: Option<crate::UiImage>,
    pub target: Option<ElementId>,
}

impl Scene {
    /// Element owning the active drag gesture, if any.
    pub fn dragging(&self) -> Option<ElementId> {
        self.drag.as_ref().map(|drag| drag.source)
    }

    /// Label and preview image of the active drag ghost. Window hosts can use
    /// them for a platform drag icon when the drag leaves the window.
    pub fn drag_preview(&self) -> Option<(&str, Option<&crate::UiImage>)> {
        self.drag
            .as_ref()
            .map(|drag| (drag.label.as_str(), drag.image.as_ref()))
    }

    /// Compatible drop target under the active drag pointer.
    pub fn drag_target(&self) -> Option<ElementId> {
        self.drag.as_ref().and_then(|drag| drag.target)
    }

    /// Replace or clear an element's drag source payload. Clearing or changing
    /// the payload of an active source cancels its gesture. Keeping the payload
    /// updates an active ghost's label and image, for example to show a count
    /// after `Action::DragBegan`.
    pub fn set_drag_source(
        &mut self,
        id: ElementId,
        source: Option<DragSource>,
    ) -> Result<(), UiError> {
        let i = *self.indices.get(&id).ok_or(UiError::MissingElement(id))?;
        if let Some(source) = &source {
            validate_drag_source(source)?;
        }
        let active = self.drag.as_ref().is_some_and(|drag| drag.source == id);
        let payload_changes = active
            && source.as_ref().map(|source| source.payload)
                != self.drag.as_ref().map(|drag| drag.payload);
        let previous_styles =
            (active && payload_changes && self.stylesheet.interaction_affects_layout())
                .then(|| self.interaction_style_snapshot());
        if active && payload_changes {
            self.cancel_capture();
        }
        if active
            && !payload_changes
            && let (Some(drag), Some(source)) = (&mut self.drag, &source)
        {
            drag.label = source.label.clone();
            drag.image = source.image.clone();
        }
        self.nodes[i].element.drag_source = source;
        if let Some(previous_styles) = previous_styles {
            self.clear_style_cache();
            self.finish_interaction_style_change(previous_styles);
        } else {
            self.paint_dirty = true;
        }
        Ok(())
    }

    /// Replace or clear an element's drop target. Removing the active target
    /// immediately publishes the next compatible ancestor, if any.
    pub fn set_drop_target(
        &mut self,
        id: ElementId,
        target: Option<DropTarget>,
    ) -> Result<(), UiError> {
        let i = *self.indices.get(&id).ok_or(UiError::MissingElement(id))?;
        if let Some(target) = &target {
            validate_drop_target(target)?;
        }
        self.nodes[i].element.drop_target = target;
        self.refresh_drag_target();
        self.paint_dirty = true;
        Ok(())
    }

    pub(super) fn drag_motion(
        &mut self,
        position: [f32; 2],
        capture: &mut Capture,
    ) -> Option<Action> {
        let source = capture.id;
        let i = *self.indices.get(&source)?;
        let definition = self.nodes[i].element.drag_source.clone()?;
        let delta = [
            position[0] - capture.origin[0],
            position[1] - capture.origin[1],
        ];
        if !capture.started && delta[0].hypot(delta[1]) < 4.0 {
            return None;
        }
        let began = !capture.started;
        if began {
            capture.started = true;
            self.capture = Some(*capture);
            self.drag = Some(DragState {
                source,
                payload: definition.payload,
                label: definition.label,
                image: definition.image,
                target: None,
            });
        }
        let payload = definition.payload;
        let previous = self.drag.as_ref().and_then(|drag| drag.target);
        let target = self.resolve_drop_target(source, payload, position);
        if let Some(drag) = &mut self.drag {
            drag.target = target;
        }
        self.paint_dirty = true;
        if began {
            Some(Action::DragBegan { source, payload })
        } else if previous != target {
            Some(Action::DragOver { source, target })
        } else {
            None
        }
    }

    /// Finish a drag at `position`. A release outside every compatible target
    /// still reports a `Drop` with `target: None` so applications can clear
    /// their transient drag state.
    pub(super) fn drag_release(&mut self, position: [f32; 2]) -> Option<Action> {
        let drag = self.drag.take()?;
        let target = self.resolve_drop_target(drag.source, drag.payload, position);
        self.paint_dirty = true;
        Some(Action::Drop {
            source: drag.source,
            payload: drag.payload,
            target,
            position,
        })
    }

    fn resolve_drop_target(
        &self,
        source: ElementId,
        payload: u64,
        position: [f32; 2],
    ) -> Option<ElementId> {
        let source_index = *self.indices.get(&source)?;
        let scope = self.modal_root();
        let mut current = self.top_node(position)?;
        loop {
            if scope.is_some_and(|root| !self.within(current, root)) {
                return None;
            }
            let node = &self.nodes[current];
            if !self.within(current, source_index)
                && self.eligible(current)
                && node
                    .element
                    .drop_target
                    .as_ref()
                    .is_some_and(|target| target.accepts(payload))
            {
                return Some(node.element.id);
            }
            current = node.parent?;
        }
    }

    pub(super) fn refresh_drag_target(&mut self) {
        let Some(drag) = &self.drag else {
            return;
        };
        let target = self.resolve_drop_target(drag.source, drag.payload, self.pointer);
        self.apply_drag_target(target);
    }

    pub(super) fn refresh_drag_target_after_layout(&mut self) {
        let Some(drag) = &self.drag else {
            return;
        };
        let (source, payload, current) = (drag.source, drag.payload, drag.target);
        let target = if self.stylesheet.interaction_affects_layout() {
            match current {
                Some(target) if self.drag_target_is_valid(target, source, payload) => Some(target),
                _ => self.resolve_drop_target(source, payload, self.pointer),
            }
        } else {
            self.resolve_drop_target(source, payload, self.pointer)
        };
        self.apply_drag_target(target);
    }

    fn drag_target_is_valid(&self, target: ElementId, source: ElementId, payload: u64) -> bool {
        let Some(target_index) = self.indices.get(&target).copied() else {
            return false;
        };
        let Some(source_index) = self.indices.get(&source).copied() else {
            return false;
        };
        self.visible(target_index)
            && self.eligible(target_index)
            && !self.within(target_index, source_index)
            && self
                .modal_root()
                .is_none_or(|root| self.within(target_index, root))
            && self.nodes[target_index]
                .element
                .drop_target
                .as_ref()
                .is_some_and(|target| target.accepts(payload))
    }

    fn apply_drag_target(&mut self, target: Option<ElementId>) {
        let Some(drag) = &self.drag else {
            return;
        };
        if target == drag.target {
            return;
        }
        let previous_styles = self
            .stylesheet
            .interaction_affects_layout()
            .then(|| self.interaction_style_snapshot());
        if let Some(drag) = &mut self.drag {
            drag.target = target;
        }
        if let Some(previous_styles) = previous_styles {
            self.clear_style_cache();
            self.finish_interaction_style_change(previous_styles);
        } else {
            self.paint_dirty = true;
        }
    }

    pub(super) fn paint_drag_ghost(scene: &mut Scene, text: &mut dyn TextMeasurer) {
        let Some(drag) = &scene.drag else {
            return;
        };
        let label = drag.label.clone();
        let image = drag.image.clone();
        let style = TextStyle {
            color: scene.theme_color("--text").unwrap_or(crate::Color::TEXT),
            font_size: 13.0,
            line_height: 18.0,
            wrap: TextWrap::None,
            ..TextStyle::default()
        };
        let measured = text.measure(&label, &style, 280.0);
        let padding = 8.0;
        // Preview images sit in a square before the label.
        let icon = if image.is_some() { 32.0 } else { 0.0 };
        let gap = if image.is_some() && !label.is_empty() {
            8.0
        } else {
            0.0
        };
        let width = (measured.size[0] + icon + gap + padding * 2.0).clamp(48.0, 300.0);
        let height = (measured.size[1].max(icon) + padding * 2.0).max(28.0);
        let viewport = scene.viewport;
        let bounds = crate::Rect::new(
            (scene.pointer[0] + 12.0)
                .min((viewport.x + viewport.width - width).max(viewport.x))
                .max(viewport.x),
            (scene.pointer[1] + 12.0)
                .min((viewport.y + viewport.height - height).max(viewport.y))
                .max(viewport.y),
            width,
            height,
        );
        let mut paint = ShapePaint::fill(
            scene
                .theme_color("--surface-menu")
                .or_else(|| scene.theme_color("--surface"))
                .unwrap_or(crate::Color::BACKGROUND),
        );
        paint.radii = CornerRadii::uniform(6.0);
        paint.border = Some(Border {
            color: scene
                .theme_color("--accent")
                .unwrap_or(crate::Color::ACCENT),
            width: 1.0,
        });
        let clip = Some(viewport);
        scene.list.commands.push(DisplayCommand::Shape {
            bounds,
            paint,
            transform: Transform2D::IDENTITY,
            clip,
        });
        if let Some(image) = image {
            scene.list.commands.push(DisplayCommand::Image {
                bounds: crate::Rect::new(
                    bounds.x + padding,
                    bounds.y + (bounds.height - icon) / 2.0,
                    icon,
                    icon,
                ),
                image,
                style: crate::ImageStyle {
                    fit: crate::ImageFit::Contain,
                    opacity: 1.0,
                    corner_radius: 4.0,
                },
                transform: Transform2D::IDENTITY,
                clip,
            });
        }
        let text_x = bounds.x + padding + icon + gap;
        scene.list.commands.push(DisplayCommand::Text {
            bounds: crate::Rect::new(
                text_x,
                bounds.y + (bounds.height - measured.size[1]) / 2.0,
                (bounds.x + bounds.width - padding - text_x).max(0.0),
                measured.size[1],
            ),
            text: label,
            style,
            transform: Transform2D::IDENTITY,
            clip: Some(bounds),
        });
    }
}

fn validate_drag_source(source: &DragSource) -> Result<(), UiError> {
    if source.label.len() > MAX_TEXT_BYTES {
        return Err(UiError::TextTooLong);
    }
    Ok(())
}

fn validate_drop_target(target: &DropTarget) -> Result<(), UiError> {
    if target
        .accept
        .as_ref()
        .is_some_and(|accept| accept.len() > MAX_DROP_PAYLOADS)
    {
        return Err(UiError::TooManyPayloads);
    }
    Ok(())
}

pub(super) fn validate_element_drag_data(element: &Element) -> Result<(), UiError> {
    if let Some(source) = &element.drag_source {
        validate_drag_source(source)?;
    }
    if let Some(target) = &element.drop_target {
        validate_drop_target(target)?;
    }
    Ok(())
}
