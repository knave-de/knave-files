use super::*;
use crate::UiImage;

/// Stable semantic identities for composed elements and text roles in CSS.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ComponentKind {
    /// Inline text span (`span` CSS selector).
    Span,
    /// Subordinate subtitle text (`subtitle` CSS selector).
    Subtitle,
    /// Small caption text (`caption` CSS selector).
    Caption,
    /// Status badge text (`badge` CSS selector).
    Badge,
    /// Alert banner text (`alert` CSS selector).
    Alert,
    /// Titled section container (`section` CSS selector).
    Section,
    /// Elevated card surface (`card` CSS selector).
    Card,
    /// Empty-state placeholder container (`empty-state` CSS selector).
    EmptyState,
    /// Primary action paired with a dropdown menu (`split-button` CSS selector).
    SplitButton,
    /// Breadcrumb trail (`breadcrumbs` CSS selector).
    Breadcrumbs,
    /// Searchable modal command palette (`command-palette` CSS selector).
    CommandPalette,
    /// Collapsible disclosure panel (`expander` CSS selector).
    Expander,
    /// Mutually exclusive group of expanders (`accordion` CSS selector).
    Accordion,
    /// Resizable two-pane split container (`split-view` CSS selector).
    SplitView,
    /// RGBA slider + swatch picker (`color-picker` CSS selector).
    ColorPicker,
}

/// Appearance intent for button styling in the theme layer.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ButtonVariant {
    /// High-emphasis primary action (`button.primary`).
    Primary,
    /// Standard secondary action (`button.secondary`).
    Secondary,
    /// Low-emphasis borderless action (`button.ghost`).
    Ghost,
    /// Dangerous or irreversible action (`button.destructive`).
    Destructive,
    /// Compact icon-only button (`button.icon`).
    Icon,
}

/// Tri-state selection value for [`Widget::MixedCheckbox`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CheckState {
    /// Deselected.
    Unchecked,
    /// Selected.
    Checked,
    /// Partially selected / indeterminate.
    Mixed,
}

/// Application-provided icon pixels and their accessible name. No desktop
/// icon lookup or shell assets are required by the toolkit.
#[derive(Clone, Debug, PartialEq)]
pub struct Icon {
    /// Backing RGBA image bitmap or scalable icon wrapper.
    pub image: UiImage,
    /// Accessible name announced for icon-only controls.
    pub name: String,
}
impl Icon {
    /// Build an auto-sized [`Widget::Icon`] element carrying this icon's accessible name.
    pub fn element(&self, id: u64) -> Element {
        let mut result = Element::new(id, Widget::Icon(self.clone())).layout(Layout {
            width: Length::Auto,
            ..Layout::default()
        });
        result.semantics.name = Some(self.name.clone());
        result
    }
}
impl Element {
    /// Construct a button tagged with a semantic [`ButtonVariant`] class.
    pub fn action_button(id: u64, label: impl Into<String>, variant: ButtonVariant) -> Self {
        let mut result = Self::new(id, Widget::Button(label.into()));
        result.button_variant = Some(variant);
        result
    }
    /// Construct a disabled button marked as semantically busy (`button:busy`).
    pub fn loading_button(id: u64, label: impl Into<String>) -> Self {
        let mut result = Self::new(id, Widget::Button(label.into()));
        result.semantics.busy = true;
        result.enabled = false;
        result
    }
    /// Construct an icon-only button with an accessible name, tooltip, and centered child image.
    pub fn icon_button(id: u64, image_id: u64, icon: &Icon) -> Self {
        let mut result = Self::action_button(id, "", ButtonVariant::Icon);
        result.semantics.name = Some(icon.name.clone());
        result.tooltip = Some(icon.name.clone());
        result.layout.flow = Flow::Overlay;
        result.layout.align = Align::Center;
        // The image is passive: hit testing and focus resolve to the button.
        result.children.push(icon.element(image_id));
        result
    }
    /// Compose a horizontal [`ComponentKind::SplitButton`] combining `primary` and `menu`.
    pub fn split_button(id: u64, primary: Element, menu: Element) -> Self {
        Self::new(id, Widget::Panel)
            .component(ComponentKind::SplitButton)
            .layout(Layout {
                flow: Flow::Row,
                ..Layout::default()
            })
            .children(vec![primary, menu])
    }
    /// Construct a [`ComponentKind::Badge`] status label.
    pub fn badge(id: u64, label: impl Into<String>) -> Self {
        let mut result = Self::new(id, Widget::Text(label.into()));
        result.semantics.role = Some(Role::Status);
        result.component = Some(ComponentKind::Badge);
        result
    }
    /// Construct a [`ComponentKind::Alert`] banner text element.
    pub fn alert(id: u64, text: impl Into<String>) -> Self {
        let mut result = Self::new(id, Widget::Text(text.into()));
        result.semantics.role = Some(Role::Alert);
        result.component = Some(ComponentKind::Alert);
        result
    }
}
