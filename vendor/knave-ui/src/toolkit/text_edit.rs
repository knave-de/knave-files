use super::{MAX_TEXT_BYTES, UiError};
use unicode_segmentation::UnicodeSegmentation;

const MAX_UNDO_HISTORY: usize = 128;

/// Behavior and validation mode for a [`TextEdit`] field.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum InputMode {
    /// Standard single-line text input (`text-input`).
    #[default]
    Text,
    /// Masked single-line password entry (`password-input`).
    Password,
    /// Multiline text editor (`multiline-input`).
    Multiline,
    /// Single-line search box cleared by Escape (`search-input`).
    Search,
    /// Numeric input stepped by Up/Down arrows (`numeric-input`).
    Numeric {
        /// Minimum valid numeric value.
        min: f64,
        /// Maximum valid numeric value.
        max: f64,
        /// Step delta applied per arrow increment.
        step: f64,
    },
}
/// Validation rules enforced on [`TextEdit`] submission and state reporting.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TextValidation {
    /// Require at least one non-whitespace character.
    pub required: bool,
    /// Optional maximum Unicode grapheme cluster count.
    pub max_graphemes: Option<usize>,
}

/// UTF-8 editing state. Selection endpoints are grapheme boundaries.
#[derive(Clone, Debug)]
pub struct TextEdit {
    text: String,
    mode: InputMode,
    validation: TextValidation,
    placeholder: String,
    cursor: usize,
    anchor: usize,
    pub(crate) preedit: String,
    undo_stack: Vec<(String, usize, usize)>,
    redo_stack: Vec<(String, usize, usize)>,
}
impl PartialEq for TextEdit {
    fn eq(&self, other: &Self) -> bool {
        self.text == other.text
            && self.mode == other.mode
            && self.validation == other.validation
            && self.placeholder == other.placeholder
            && self.cursor == other.cursor
            && self.anchor == other.anchor
            && self.preedit == other.preedit
    }
}
impl TextEdit {
    /// Construct a single-line text field initialized with `text` (control characters stripped).
    pub fn new(text: impl Into<String>) -> Result<Self, UiError> {
        let text = text.into();
        if text.len() > MAX_TEXT_BYTES {
            return Err(UiError::TextTooLong);
        }
        let text: String = text.chars().filter(|c| !c.is_control()).collect();
        Ok(Self {
            mode: InputMode::Text,
            validation: TextValidation::default(),
            placeholder: String::new(),
            cursor: text.len(),
            anchor: text.len(),
            text,
            preedit: String::new(),
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
        })
    }
    /// Set the [`InputMode`], validating finite positive numeric bounds and step.
    pub fn with_mode(mut self, mode: InputMode) -> Result<Self, UiError> {
        if let InputMode::Numeric { min, max, step } = mode
            && (!min.is_finite()
                || !max.is_finite()
                || !step.is_finite()
                || min > max
                || step <= 0.0)
        {
            return Err(UiError::InvalidRange);
        }
        self.mode = mode;
        Ok(self)
    }
    /// Construct multiline state without stripping line breaks.
    pub fn multiline(text: impl Into<String>) -> Result<Self, UiError> {
        let mut result = Self::new("")?.with_mode(InputMode::Multiline)?;
        let text = text.into();
        if text.len() > MAX_TEXT_BYTES {
            return Err(UiError::TextTooLong);
        }
        result.insert(&text);
        result.undo_stack.clear();
        Ok(result)
    }
    /// Set placeholder text displayed when the field is empty.
    pub fn with_placeholder(mut self, placeholder: impl Into<String>) -> Result<Self, UiError> {
        let placeholder = placeholder.into();
        if placeholder.len() > MAX_TEXT_BYTES {
            return Err(UiError::TextTooLong);
        }
        self.placeholder = placeholder.chars().filter(|c| !c.is_control()).collect();
        Ok(self)
    }
    /// Return the configured placeholder string.
    pub fn placeholder(&self) -> &str {
        &self.placeholder
    }
    /// Return the active [`InputMode`].
    pub fn mode(&self) -> InputMode {
        self.mode
    }
    /// Attach [`TextValidation`] rules to this field.
    pub fn with_validation(mut self, validation: TextValidation) -> Self {
        self.validation = validation;
        self
    }
    /// Validate the current value, returning a user-facing error message if invalid.
    pub fn validation_message(&self) -> Option<&'static str> {
        if self.validation.required && self.text.trim().is_empty() {
            return Some("A value is required");
        }
        if self
            .validation
            .max_graphemes
            .is_some_and(|max| self.text.graphemes(true).count() > max)
        {
            return Some("The value is too long");
        }
        if let InputMode::Numeric { min, max, .. } = self.mode {
            let Ok(value) = self.text.parse::<f64>() else {
                return Some("Enter a number");
            };
            if !value.is_finite() || value < min || value > max {
                return Some("The number is outside the allowed range");
            }
        }
        None
    }
    /// Return the visible string (`•`-masked when [`InputMode::Password`] is active).
    pub fn display_text(&self) -> String {
        if self.mode == InputMode::Password {
            "•".repeat(self.text.graphemes(true).count())
        } else {
            self.text.clone()
        }
    }
    pub(super) fn map_display_carets(&self, layout: &mut super::TextLayout) {
        if self.mode != InputMode::Password {
            return;
        }
        let original: Vec<_> = self
            .text
            .grapheme_indices(true)
            .map(|(i, _)| i)
            .chain([self.text.len()])
            .collect();
        for caret in &mut layout.carets {
            caret.byte = original
                .get(caret.byte / '•'.len_utf8())
                .copied()
                .unwrap_or(self.text.len());
        }
    }
    pub(super) fn increment(&mut self, direction: f64) -> bool {
        let InputMode::Numeric { min, max, step } = self.mode else {
            return false;
        };
        let value = self.text.parse::<f64>().unwrap_or(min);
        let next = (value + direction * step).clamp(min, max);
        if !next.is_finite() {
            return false;
        }
        let text = next.to_string();
        if text == self.text {
            return false;
        }
        self.select_all();
        self.insert(&text)
    }
    /// Return the raw underlying UTF-8 text value.
    pub fn text(&self) -> &str {
        &self.text
    }
    /// Return the UTF-8 byte offset of the selection anchor.
    pub fn anchor(&self) -> usize {
        self.anchor
    }
    /// Return the UTF-8 byte offset of the active caret.
    pub fn cursor(&self) -> usize {
        self.cursor
    }
    /// Return the normalized selection byte range (`start..end`).
    pub fn selection(&self) -> std::ops::Range<usize> {
        self.cursor.min(self.anchor)..self.cursor.max(self.anchor)
    }
    /// Return the currently selected UTF-8 slice.
    pub fn selected_text(&self) -> &str {
        &self.text[self.selection()]
    }
    /// Select all text in the field.
    pub fn select_all(&mut self) {
        self.anchor = 0;
        self.cursor = self.text.len();
    }
    /// Snap the caret to the nearest grapheme boundary at or before `byte`, optionally extending selection.
    pub fn place(&mut self, byte: usize, extend: bool) {
        self.cursor = self
            .text
            .grapheme_indices(true)
            .map(|(i, _)| i)
            .chain([self.text.len()])
            .take_while(|i| *i <= byte)
            .last()
            .unwrap_or(0);
        if !extend {
            self.anchor = self.cursor;
        }
    }
    /// Move the caret one grapheme cluster left or right, optionally extending the selection.
    pub fn move_cursor(&mut self, right: bool, extend: bool) {
        let range = self.selection();
        if !extend && !range.is_empty() {
            self.place(if right { range.end } else { range.start }, false);
            return;
        }
        let next = if right {
            self.text
                .grapheme_indices(true)
                .map(|(i, _)| i)
                .find(|i| *i > self.cursor)
                .unwrap_or(self.text.len())
        } else {
            self.text
                .grapheme_indices(true)
                .map(|(i, _)| i)
                .take_while(|i| *i < self.cursor)
                .last()
                .unwrap_or(0)
        };
        self.place(next, extend);
    }
    /// Move the caret by one Unicode word boundary. Password fields move to
    /// the field edges without exposing word structure.
    pub fn move_word(&mut self, right: bool, extend: bool) {
        if self.mode == InputMode::Password {
            self.place(if right { self.text.len() } else { 0 }, extend);
            return;
        }
        let target = if right {
            self.text
                .split_word_bound_indices()
                .filter_map(|(start, seg)| {
                    let end = start + seg.len();
                    (end > self.cursor && !seg.chars().all(char::is_whitespace)).then_some(end)
                })
                .next()
                .unwrap_or(self.text.len())
        } else {
            self.text
                .split_word_bound_indices()
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .find(|(start, seg)| *start < self.cursor && !seg.chars().all(char::is_whitespace))
                .map_or(0, |(start, _)| start)
        };
        self.place(target, extend);
    }
    /// Select the Unicode word containing `byte`. Password fields select all
    /// characters so word boundaries are never leaked.
    pub fn select_word_at(&mut self, byte: usize) {
        if self.mode == InputMode::Password {
            self.select_all();
            return;
        }
        let clamped = self
            .text
            .grapheme_indices(true)
            .map(|(i, _)| i)
            .chain([self.text.len()])
            .take_while(|i| *i <= byte)
            .last()
            .unwrap_or(0);
        let segments: Vec<_> = self.text.split_word_bound_indices().collect();
        if let Some((index, &(start, seg))) = segments
            .iter()
            .enumerate()
            .find(|(_, (start, seg))| clamped >= *start && clamped < *start + seg.len())
        {
            if clamped == start
                && seg.chars().all(char::is_whitespace)
                && index > 0
                && !segments[index - 1].1.chars().all(char::is_whitespace)
            {
                let (prev_start, prev_seg) = segments[index - 1];
                self.anchor = prev_start;
                self.cursor = prev_start + prev_seg.len();
            } else {
                self.anchor = start;
                self.cursor = start + seg.len();
            }
        } else if let Some(&(start, seg)) = segments.last() {
            self.anchor = start;
            self.cursor = start + seg.len();
        }
    }
    /// Delete the current selection, or the word before/after the caret.
    pub fn delete_word(&mut self, forward: bool) -> bool {
        if self.selection().is_empty() {
            self.move_word(forward, true);
        }
        self.insert("")
    }
    fn push_undo(&mut self) {
        if self.undo_stack.len() >= MAX_UNDO_HISTORY {
            self.undo_stack.remove(0);
        }
        self.undo_stack
            .push((self.text.clone(), self.cursor, self.anchor));
        self.redo_stack.clear();
    }
    /// Restore the previous editing state if available.
    pub fn undo(&mut self) -> bool {
        let Some((text, cursor, anchor)) = self.undo_stack.pop() else {
            return false;
        };
        if self.redo_stack.len() >= MAX_UNDO_HISTORY {
            self.redo_stack.remove(0);
        }
        self.redo_stack
            .push((self.text.clone(), self.cursor, self.anchor));
        self.text = text;
        self.cursor = cursor;
        self.anchor = anchor;
        self.preedit.clear();
        true
    }
    /// Reapply the most recently undone edit if available.
    pub fn redo(&mut self) -> bool {
        let Some((text, cursor, anchor)) = self.redo_stack.pop() else {
            return false;
        };
        if self.undo_stack.len() >= MAX_UNDO_HISTORY {
            self.undo_stack.remove(0);
        }
        self.undo_stack
            .push((self.text.clone(), self.cursor, self.anchor));
        self.text = text;
        self.cursor = cursor;
        self.anchor = anchor;
        self.preedit.clear();
        true
    }
    /// Insert `text` over the current selection, pushing an undo snapshot and returning whether anything changed.
    pub fn insert(&mut self, text: &str) -> bool {
        let filtered: String = text
            .chars()
            .filter(|c| !c.is_control() || (self.mode == InputMode::Multiline && *c == '\n'))
            .collect();
        if matches!(self.mode, InputMode::Numeric { .. })
            && !filtered
                .chars()
                .all(|c| c.is_ascii_digit() || matches!(c, '-' | '+' | '.' | 'e' | 'E'))
        {
            return false;
        }
        let range = self.selection();
        if self.text.len() - range.len() + filtered.len() > MAX_TEXT_BYTES {
            return false;
        }
        if filtered.is_empty() && range.is_empty() {
            return false;
        }
        self.push_undo();
        self.text.replace_range(range.clone(), &filtered);
        self.cursor = range.start + filtered.len();
        self.anchor = self.cursor;
        self.preedit.clear();
        true
    }
    /// Delete the selection, or one grapheme forward (`Delete`) or backward (`Backspace`).
    pub fn delete(&mut self, forward: bool) -> bool {
        if self.selection().is_empty() {
            self.move_cursor(forward, true);
        }
        self.insert("")
    }
    /// Delete `before` and `after` UTF-8 bytes around the caret for IME surrounding-text edits.
    pub fn delete_surrounding(&mut self, before: u32, after: u32) -> bool {
        let Some(start) = self.cursor.checked_sub(before as usize) else {
            return false;
        };
        let Some(end) = self
            .cursor
            .checked_add(after as usize)
            .filter(|end| *end <= self.text.len())
        else {
            return false;
        };
        if !self.text.is_char_boundary(start) || !self.text.is_char_boundary(end) || start == end {
            return false;
        }
        self.push_undo();
        self.text.replace_range(start..end, "");
        self.cursor = start;
        self.anchor = start;
        true
    }
    /// Update the active IME composition preedit string.
    pub fn set_preedit(&mut self, text: &str) -> Result<(), UiError> {
        if text.len() > MAX_TEXT_BYTES {
            return Err(UiError::TextTooLong);
        }
        self.preedit = text.chars().filter(|c| !c.is_control()).collect();
        Ok(())
    }
}
