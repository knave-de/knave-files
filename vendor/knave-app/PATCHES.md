# Local knave-app changes

Based on the MIT-licensed knave-app 0.0.2 crate. The application trait exposes modifier changes and window resize notifications so Files can interpret pointer gestures and recalculate its grid. The host clears modifiers on focus loss. The local manifest omits the upstream examples.

On Wayland, a dedicated calloop queue handles file drag offers and pointer serials on the shared display. The host joins the dispatcher before destroying the window. The destination owns every transfer. The source never deletes files on completion.
The window host also skips redundant cursor and input method updates during pointer motion.

Portal callers can supply a parent handle through WindowOptions. X11 windows receive transient and dialog properties before mapping. Wayland imports exported parents on the existing display queue with xdg-foreign v2 or v1 when available.

When a drag leaves the window, the Wayland drag carries the scene's drag preview image as its icon. The image is fitted into a 48px square, rendered at 2x when the compositor supports buffer scale, and placed 12px below and right of the pointer like the in-window ghost. Without wl_compositor or wl_shm, the drag proceeds without an icon.

Applications can see pointer press, motion and release before the scene through `Application::pointer`, and returning `true` consumes the input. `Application::overlay` returns extra display commands painted above application content and below menus, tooltips and drag previews. Files uses both for rubber-band selection.
Wheel scrolling also goes through `Application::pointer`, so a drag gesture can scroll and react to it.
