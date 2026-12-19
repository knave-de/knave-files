#![warn(missing_docs)]
//! Event-driven, single-window `winit` and `wgpu` host for retained [`knave_ui`] scenes.
//!
//! Implement [`Application`] for your state and action handling, then pass it to
//! [`run`], [`run_unthemed`], [`run_with_theme_provider`], or [`run_with_options`].
//!
//! Guides and widget references live on the
//! [Knave UI documentation site](https://knave-de.github.io/ui/overview/)
//! ([Application Model](https://knave-de.github.io/ui/application-model/) ·
//! [Getting Started](https://knave-de.github.io/ui/getting-started/)).
//! See [`knave-ui`](https://docs.rs/knave-ui) for scene/widget primitives and
//! [`knave-renderer`](https://docs.rs/knave-renderer) for the underlying GPU painter.
//!
//! ```no_run
//! use knave_app::{AppContext, AppResult, Application};
//! use knave_ui::toolkit::{Action, Element, Scene, Widget};
//!
//! struct Demo {
//!     scene: Scene,
//! }
//!
//! impl Application for Demo {
//!     fn scene(&mut self) -> &mut Scene {
//!         &mut self.scene
//!     }
//!
//!     fn action(&mut self, action: Action, ctx: &mut AppContext<'_>) -> AppResult {
//!         if matches!(action, Action::Activated(_)) {
//!             ctx.close();
//!         }
//!         Ok(())
//!     }
//! }
//!
//! # fn main() -> AppResult {
//! let scene = Scene::new(Element::new(1, Widget::Button("Quit".into())))?;
//! knave_app::run("Demo", [400.0, 240.0], Demo { scene })
//! # }
//! ```

mod clipboard;
mod drag;
mod parent;
mod theme;

use std::{error::Error, fmt, path::PathBuf, sync::Arc};

use knave_renderer::WgpuPainter;
use knave_ui::{DisplayCommand, Transform2D, UiImage, toolkit::*};
use winit::{
    application::ApplicationHandler,
    dpi::{LogicalPosition, LogicalSize},
    event::{ElementState, Ime, MouseButton, MouseScrollDelta, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy},
    keyboard::{Key as NativeKey, ModifiersState, NamedKey},
    window::{CursorIcon, Fullscreen, Icon as WindowIcon, Window, WindowId},
};

pub use theme::{ThemeProvider, ThemeSelection};

/// Fallible return type used by [`Application`] hooks and host runners.
pub type AppResult<T = ()> = Result<T, Box<dyn Error>>;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum HostEvent {
    DragReady,
    DesktopTheme,
    ThemeFile,
    Wake,
}

/// Configuration for a standalone window launched via [`run_with_options`].
#[non_exhaustive]
#[derive(Clone)]
pub struct WindowOptions {
    /// Initial window title.
    pub title: String,
    /// Initial inner size in logical pixels (`[width, height]`).
    pub size: [f64; 2],
    /// Optional minimum inner size in logical pixels (`[width, height]`).
    pub min_size: Option<[f64; 2]>,
    /// Optional maximum inner size in logical pixels (`[width, height]`).
    pub max_size: Option<[f64; 2]>,
    /// Whether the user can resize the window.
    pub resizable: bool,
    /// Whether the window starts maximized.
    pub maximized: bool,
    /// Whether compositor or platform window decorations are requested.
    pub decorations: bool,
    /// Optional Linux application identifier (`app_id` on Wayland, `WM_CLASS` on X11).
    pub app_id: Option<String>,
    portal_parent: Option<(String, bool)>,
    /// Optional window icon image.
    pub icon: Option<UiImage>,
    /// Optional custom theme provider replacing portal theme tracking.
    pub theme_provider: Option<Arc<dyn ThemeProvider>>,
    /// Whether to follow the desktop `org.freedesktop.portal.Settings` color scheme.
    pub follow_desktop_theme: bool,
}

impl fmt::Debug for WindowOptions {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WindowOptions")
            .field("title", &self.title)
            .field("size", &self.size)
            .field("min_size", &self.min_size)
            .field("max_size", &self.max_size)
            .field("resizable", &self.resizable)
            .field("maximized", &self.maximized)
            .field("decorations", &self.decorations)
            .field("app_id", &self.app_id)
            .field("icon", &self.icon)
            .field("has_theme_provider", &self.theme_provider.is_some())
            .field("follow_desktop_theme", &self.follow_desktop_theme)
            .finish()
    }
}

impl WindowOptions {
    /// Create window options with the given title and logical `[width, height]`.
    pub fn new(title: impl Into<String>, size: [f64; 2]) -> Self {
        Self {
            title: title.into(),
            size,
            min_size: None,
            max_size: None,
            resizable: true,
            maximized: false,
            decorations: true,
            app_id: None,
            portal_parent: None,
            icon: None,
            theme_provider: None,
            follow_desktop_theme: true,
        }
    }

    /// Attach a portal dialog to the calling application when supported.
    pub fn portal_parent(mut self, parent: Option<(String, bool)>) -> Self {
        self.portal_parent = parent;
        self
    }

    /// Set the minimum inner window size in logical pixels (`[width, height]`).
    pub fn min_size(mut self, size: [f64; 2]) -> Self {
        self.min_size = Some(size);
        self
    }

    /// Set the maximum inner window size in logical pixels (`[width, height]`).
    pub fn max_size(mut self, size: [f64; 2]) -> Self {
        self.max_size = Some(size);
        self
    }

    /// Set whether the window can be resized by the user.
    pub fn resizable(mut self, resizable: bool) -> Self {
        self.resizable = resizable;
        self
    }

    /// Set whether the window starts maximized.
    pub fn maximized(mut self, maximized: bool) -> Self {
        self.maximized = maximized;
        self
    }

    /// Set whether window decorations are requested.
    pub fn decorations(mut self, decorations: bool) -> Self {
        self.decorations = decorations;
        self
    }

    /// Set the Linux Wayland `app_id` / X11 `WM_CLASS` identifier.
    pub fn app_id(mut self, app_id: impl Into<String>) -> Self {
        self.app_id = Some(app_id.into());
        self
    }

    /// Set the window icon.
    pub fn icon(mut self, icon: UiImage) -> Self {
        self.icon = Some(icon);
        self
    }

    /// Attach a custom [`ThemeProvider`] and disable automatic portal theme sync.
    pub fn theme_provider(mut self, provider: Arc<dyn ThemeProvider>) -> Self {
        self.theme_provider = Some(provider);
        self.follow_desktop_theme = false;
        self
    }

    /// Enable or disable following the desktop Settings portal color scheme.
    pub fn follow_desktop_theme(mut self, follow: bool) -> Self {
        self.follow_desktop_theme = follow;
        self
    }

    fn validate(&self) -> AppResult {
        if !valid_size(self.size) {
            return Err("window dimensions must be finite and positive".into());
        }
        if self.min_size.is_some_and(|s| !valid_size(s)) {
            return Err("minimum window dimensions must be finite and positive".into());
        }
        if self.max_size.is_some_and(|s| !valid_size(s)) {
            return Err("maximum window dimensions must be finite and positive".into());
        }
        if let (Some(min), Some(max)) = (self.min_size, self.max_size)
            && (min[0] > max[0] || min[1] > max[1])
        {
            return Err("minimum window dimensions cannot exceed maximum dimensions".into());
        }
        if let Some(icon) = &self.icon {
            window_icon(icon)?;
        }
        Ok(())
    }
}

/// Thread-safe handle used by background tasks to wake the window event loop.
#[derive(Clone, Debug)]
pub struct WakeHandle {
    proxy: EventLoopProxy<HostEvent>,
}

impl WakeHandle {
    /// Wake the window event loop so [`Application::wake`] runs on the main thread.
    ///
    /// Returns `false` if the event loop has already terminated.
    pub fn wake(&self) -> bool {
        self.proxy.send_event(HostEvent::Wake).is_ok()
    }
}

/// A native keyboard event forwarded when the retained scene did not consume it.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq)]
pub struct KeyEvent {
    /// Logical key identifier.
    pub key: Key,
    /// `true` on key press, `false` on key release.
    pub pressed: bool,
    /// `true` for OS key-repeat events.
    pub repeat: bool,
    /// Active modifier keys when the event fired.
    pub modifiers: KeyModifiers,
    /// Optional committed UTF-8 text associated with this key event.
    pub text: Option<String>,
}

impl KeyEvent {
    /// Construct a keyboard event, primarily useful in tests.
    pub fn new(key: Key, pressed: bool, repeat: bool, modifiers: KeyModifiers) -> Self {
        Self {
            key,
            pressed,
            repeat,
            modifiers,
            text: None,
        }
    }

    /// Attach committed UTF-8 text to this event.
    pub fn text(mut self, text: impl Into<String>) -> Self {
        self.text = Some(text.into());
        self
    }

    /// Returns `true` for a non-repeated key press using the platform primary
    /// shortcut modifier (`Cmd` on macOS, `Ctrl` elsewhere) without `Shift` or `Alt`.
    pub fn is_shortcut(&self, key: Key) -> bool {
        self.pressed
            && !self.repeat
            && self.key == key
            && self.modifiers.primary()
            && !self.modifiers.shift
            && !self.modifiers.alt
    }
}

enum ContextBackend<'a> {
    Live {
        window: &'a Window,
        clipboard: &'a mut clipboard::Clipboard,
        proxy: &'a EventLoopProxy<HostEvent>,
        title: &'a mut String,
        close_requested: &'a mut bool,
        redraw_requested: &'a mut bool,
    },
    Headless {
        size: [f32; 2],
        scale_factor: f64,
        title: String,
        close_requested: bool,
        redraw_requested: bool,
        resizable: bool,
        maximized: bool,
        minimized: bool,
        fullscreen: bool,
        min_size: Option<[f64; 2]>,
        max_size: Option<[f64; 2]>,
        clipboard: String,
    },
}

/// Host capabilities exposed to [`Application`] callbacks.
pub struct AppContext<'a> {
    backend: ContextBackend<'a>,
}

impl AppContext<'static> {
    /// Construct an isolated headless context for unit testing [`Application`] callbacks.
    pub fn headless(size: [f32; 2], scale_factor: f64) -> Self {
        Self {
            backend: ContextBackend::Headless {
                size,
                scale_factor,
                title: String::new(),
                close_requested: false,
                redraw_requested: false,
                resizable: true,
                maximized: false,
                minimized: false,
                fullscreen: false,
                min_size: None,
                max_size: None,
                clipboard: String::new(),
            },
        }
    }
}

impl<'a> AppContext<'a> {
    /// Return the current window title.
    pub fn title(&self) -> &str {
        match &self.backend {
            ContextBackend::Live { title, .. } => title,
            ContextBackend::Headless { title, .. } => title,
        }
    }

    /// Update the window title.
    pub fn set_title(&mut self, title: impl Into<String>) {
        let next = title.into();
        match &mut self.backend {
            ContextBackend::Live { window, title, .. } => {
                **title = next;
                window.set_title(title);
            }
            ContextBackend::Headless { title, .. } => *title = next,
        }
    }

    /// Request window closure after the current callback completes.
    pub fn close(&mut self) {
        match &mut self.backend {
            ContextBackend::Live {
                close_requested, ..
            } => **close_requested = true,
            ContextBackend::Headless {
                close_requested, ..
            } => *close_requested = true,
        }
    }

    /// Return `true` if window closure has been requested.
    pub fn is_close_requested(&self) -> bool {
        match &self.backend {
            ContextBackend::Live {
                close_requested, ..
            } => **close_requested,
            ContextBackend::Headless {
                close_requested, ..
            } => *close_requested,
        }
    }

    /// Enable or disable user window resizing.
    pub fn set_resizable(&mut self, resizable: bool) {
        match &mut self.backend {
            ContextBackend::Live { window, .. } => window.set_resizable(resizable),
            ContextBackend::Headless {
                resizable: slot, ..
            } => *slot = resizable,
        }
    }

    /// Set or clear the minimum inner window size in logical pixels.
    pub fn set_min_size(&mut self, size: Option<[f64; 2]>) {
        if size.is_some_and(|s| !valid_size(s)) {
            return;
        }
        match &mut self.backend {
            ContextBackend::Live { window, .. } => {
                window.set_min_inner_size(size.map(|[w, h]| LogicalSize::new(w, h)));
            }
            ContextBackend::Headless { min_size, .. } => *min_size = size,
        }
    }

    /// Set or clear the maximum inner window size in logical pixels.
    pub fn set_max_size(&mut self, size: Option<[f64; 2]>) {
        if size.is_some_and(|s| !valid_size(s)) {
            return;
        }
        match &mut self.backend {
            ContextBackend::Live { window, .. } => {
                window.set_max_inner_size(size.map(|[w, h]| LogicalSize::new(w, h)));
            }
            ContextBackend::Headless { max_size, .. } => *max_size = size,
        }
    }

    /// Maximize or unmaximize the window.
    pub fn set_maximized(&mut self, maximized: bool) {
        match &mut self.backend {
            ContextBackend::Live { window, .. } => window.set_maximized(maximized),
            ContextBackend::Headless {
                maximized: slot, ..
            } => *slot = maximized,
        }
    }

    /// Return `true` if the window is currently maximized.
    pub fn is_maximized(&self) -> bool {
        match &self.backend {
            ContextBackend::Live { window, .. } => window.is_maximized(),
            ContextBackend::Headless { maximized, .. } => *maximized,
        }
    }

    /// Minimize or restore the window.
    pub fn set_minimized(&mut self, minimized: bool) {
        match &mut self.backend {
            ContextBackend::Live { window, .. } => window.set_minimized(minimized),
            ContextBackend::Headless {
                minimized: slot, ..
            } => *slot = minimized,
        }
    }

    /// Enter or exit borderless fullscreen mode.
    pub fn set_fullscreen(&mut self, fullscreen: bool) {
        match &mut self.backend {
            ContextBackend::Live { window, .. } => window.set_fullscreen(if fullscreen {
                Some(Fullscreen::Borderless(None))
            } else {
                None
            }),
            ContextBackend::Headless {
                fullscreen: slot, ..
            } => *slot = fullscreen,
        }
    }

    /// Return `true` if the window is currently fullscreen.
    pub fn is_fullscreen(&self) -> bool {
        match &self.backend {
            ContextBackend::Live { window, .. } => window.fullscreen().is_some(),
            ContextBackend::Headless { fullscreen, .. } => *fullscreen,
        }
    }

    /// Set or clear the window icon from an RGBA [`UiImage`].
    pub fn set_window_icon(&mut self, icon: Option<&UiImage>) -> Result<(), String> {
        let converted = icon.map(window_icon).transpose()?;
        if let ContextBackend::Live { window, .. } = &mut self.backend {
            window.set_window_icon(converted);
        }
        Ok(())
    }

    /// Return the current inner window size in logical pixels (`[width, height]`).
    pub fn inner_size(&self) -> [f32; 2] {
        match &self.backend {
            ContextBackend::Live { window, .. } => {
                let logical = window.inner_size().to_logical::<f32>(window.scale_factor());
                [logical.width, logical.height]
            }
            ContextBackend::Headless { size, .. } => *size,
        }
    }

    /// Return the current display scale factor (physical pixels per logical pixel).
    pub fn scale_factor(&self) -> f64 {
        match &self.backend {
            ContextBackend::Live { window, .. } => window.scale_factor(),
            ContextBackend::Headless { scale_factor, .. } => *scale_factor,
        }
    }

    /// Schedule a window redraw on the next pass of the event loop.
    pub fn request_redraw(&mut self) {
        match &mut self.backend {
            ContextBackend::Live {
                window,
                redraw_requested,
                ..
            } => {
                **redraw_requested = true;
                window.request_redraw();
            }
            ContextBackend::Headless {
                redraw_requested, ..
            } => *redraw_requested = true,
        }
    }

    /// Return `true` if a redraw has been requested during or since the last frame.
    pub fn is_redraw_requested(&self) -> bool {
        match &self.backend {
            ContextBackend::Live {
                redraw_requested, ..
            } => **redraw_requested,
            ContextBackend::Headless {
                redraw_requested, ..
            } => *redraw_requested,
        }
    }

    /// Return a cloneable handle to wake the window event loop from worker threads.
    /// Returns `None` in headless test contexts.
    pub fn wake_handle(&self) -> Option<WakeHandle> {
        match &self.backend {
            ContextBackend::Live { proxy, .. } => Some(WakeHandle {
                proxy: (*proxy).clone(),
            }),
            ContextBackend::Headless { .. } => None,
        }
    }

    /// Store UTF-8 `text` in the platform clipboard.
    pub fn clipboard_store(&mut self, text: String) -> AppResult {
        match &mut self.backend {
            ContextBackend::Live { clipboard, .. } => clipboard.store(text),
            ContextBackend::Headless { clipboard, .. } => {
                *clipboard = text;
                Ok(())
            }
        }
    }

    /// Read plain UTF-8 text from the platform clipboard.
    pub fn clipboard_load(&mut self) -> AppResult<String> {
        match &mut self.backend {
            ContextBackend::Live { clipboard, .. } => clipboard.load(),
            ContextBackend::Headless { clipboard, .. } => Ok(clipboard.clone()),
        }
    }
}

/// Application state and service integration stay outside the UI scene.
pub trait Application {
    /// URIs and private modifier flags for a drag leaving the client area.
    fn drag_uris(&mut self, _source: ElementId) -> Option<(Vec<u8>, u8)> {
        None
    }
    /// One incoming Wayland URI offer, including its final logical position.
    fn drop_uris(
        &mut self,
        _bytes: Vec<u8>,
        _private: bool,
        _point: [f32; 2],
        _ctx: &mut AppContext,
    ) -> AppResult {
        Ok(())
    }

    /// Current pointer modifiers, cleared whenever the window loses focus.
    fn modifiers_changed(&mut self, _modifiers: KeyModifiers) {}
    /// Notification after the backing surface has been resized.
    fn resized(&mut self, _ctx: &mut AppContext<'_>) -> AppResult {
        Ok(())
    }

    /// Application ID used on Wayland (`app_id`) and X11 (`WM_CLASS`).
    fn app_id(&self) -> Option<&str> {
        None
    }
    /// Called after the common text engine and window context are available, before the first frame.
    fn ready(&mut self, _text: &mut dyn TextMeasurer, _ctx: &mut AppContext<'_>) -> AppResult {
        Ok(())
    }
    /// Called when the theme scheme is applied, including before the first frame.
    fn theme_changed(&mut self, _theme: Theme) -> AppResult {
        Ok(())
    }
    /// Called after a provider applies a theme policy, including contrast and chroma.
    /// Existing applications can keep overriding `theme_changed` to react to the scheme.
    fn theme_policy_changed(&mut self, policy: ThemePolicy) -> AppResult {
        self.theme_changed(policy.scheme)
    }
    /// Rebuild theme-dependent cached content using the text engine after a live update.
    fn refresh_theme(
        &mut self,
        _text: &mut dyn TextMeasurer,
        _ctx: &mut AppContext<'_>,
    ) -> AppResult {
        Ok(())
    }
    /// Called after input actions with the common text engine and window context available.
    fn after_action(
        &mut self,
        _text: &mut dyn TextMeasurer,
        _ctx: &mut AppContext<'_>,
    ) -> AppResult {
        Ok(())
    }
    /// Pointer press, motion, release and wheel scrolling before the scene sees them, for
    /// gestures the scene has no widget for (such as rubber-band selection).
    /// Return `true` to consume the input.
    fn pointer(&mut self, _input: &Input, _ctx: &mut AppContext<'_>) -> AppResult<bool> {
        Ok(false)
    }
    /// Extra display commands painted above application content and below
    /// menus, tooltips and drag previews, in logical pixels.
    fn overlay(&mut self) -> Vec<DisplayCommand> {
        Vec::new()
    }
    /// Borrow the retained [`Scene`] managed by this application.
    fn scene(&mut self) -> &mut Scene;
    /// Clipboard effects are handled before delivery; cut also reports the edited value.
    fn action(&mut self, action: Action, ctx: &mut AppContext<'_>) -> AppResult;
    /// Called for keyboard events not consumed by the retained scene (for example `Ctrl+K`, `F5`).
    /// Return `true` to mark the key handled and suppress follow-up `Input::Text` insertion.
    fn key_event(&mut self, _event: &KeyEvent, _ctx: &mut AppContext<'_>) -> AppResult<bool> {
        Ok(false)
    }
    /// Called when the user requests closing the window. Return `false` to cancel closure.
    fn close_requested(&mut self, _ctx: &mut AppContext<'_>) -> AppResult<bool> {
        Ok(true)
    }
    /// Called on the main thread when a [`WakeHandle::wake`] signal is processed.
    fn wake(&mut self, _text: &mut dyn TextMeasurer, _ctx: &mut AppContext<'_>) -> AppResult {
        Ok(())
    }
    /// Called when a file path is dropped onto the application window.
    fn file_dropped(&mut self, _path: PathBuf, _ctx: &mut AppContext<'_>) -> AppResult {
        Ok(())
    }
    /// Recoverable platform clipboard failures do not close the application.
    fn clipboard_error(&mut self, error: &dyn Error) {
        log::warn!("clipboard: {error}");
    }
}

/// Run one window following the desktop theme preference.
pub fn run(title: &str, size: [f64; 2], app: impl Application + 'static) -> AppResult {
    run_with_options(WindowOptions::new(title, size), app)
}

/// Run one window with a caller-supplied theme and optional live file updates.
///
/// On Linux, the provider's watched paths are monitored until the window closes.
/// The provider is responsible for resolving application-owned configuration
/// into a [`ThemeSelection`].
pub fn run_with_theme_provider(
    title: &str,
    size: [f64; 2],
    app: impl Application + 'static,
    provider: Arc<dyn ThemeProvider>,
) -> AppResult {
    run_with_options(
        WindowOptions::new(title, size).theme_provider(provider),
        app,
    )
}

/// Run without changing the application's theme.
pub fn run_unthemed(title: &str, size: [f64; 2], app: impl Application + 'static) -> AppResult {
    run_with_options(
        WindowOptions::new(title, size).follow_desktop_theme(false),
        app,
    )
}

/// Run one window configured with [`WindowOptions`].
pub fn run_with_options(
    mut options: WindowOptions,
    mut app: impl Application + 'static,
) -> AppResult {
    options.validate()?;
    let event_loop = EventLoop::<HostEvent>::with_user_event().build()?;
    event_loop.set_control_flow(ControlFlow::Wait);
    let proxy = event_loop.create_proxy();
    let provider = options.theme_provider.take();
    let follow_desktop = options.follow_desktop_theme;
    if let Some(provider) = &provider {
        match provider.load() {
            Ok(selection) => match theme::apply(app.scene(), &selection) {
                Ok(_) => app.theme_policy_changed(selection.policy)?,
                Err(error) => {
                    log::warn!("theme stylesheet: {error}");
                    theme::apply_fallback(app.scene(), &selection)?;
                    app.theme_policy_changed(selection.policy)?;
                }
            },
            Err(error) => log::warn!("theme provider: {error}"),
        }
    }
    #[cfg(target_os = "linux")]
    let theme_provider = provider;
    #[cfg(target_os = "linux")]
    let watcher = theme_provider
        .as_ref()
        .filter(|provider| !provider.watch_paths().is_empty())
        .and_then(|provider| {
            let proxy = proxy.clone();
            match theme::Watcher::start(provider.clone(), move || {
                proxy.send_event(HostEvent::ThemeFile).is_ok()
            }) {
                Ok(watcher) => Some(watcher),
                Err(error) => {
                    log::warn!("theme watcher: {error}");
                    None
                }
            }
        });
    #[cfg(target_os = "linux")]
    let desktop_watcher = if follow_desktop {
        let proxy = proxy.clone();
        match theme::DesktopWatcher::start(move || {
            proxy.send_event(HostEvent::DesktopTheme).is_ok()
        }) {
            Ok(watcher) => Some(watcher),
            Err(error) => {
                log::warn!("desktop theme: {error}");
                None
            }
        }
    } else {
        None
    };
    #[cfg(target_os = "linux")]
    if let Some(watcher) = &desktop_watcher
        && let Some(scheme) = *watcher.scheme.lock().unwrap()
    {
        app.scene().set_theme(scheme)?;
    }
    if follow_desktop {
        let policy = app.scene().theme_policy();
        app.theme_policy_changed(policy)?;
    }
    let title = options.title.clone();
    let mut host = Host {
        #[cfg(target_os = "linux")]
        desktop_watcher,
        #[cfg(target_os = "linux")]
        watcher,
        #[cfg(target_os = "linux")]
        theme_provider,
        proxy,
        title,
        options,
        app,
        gpu: None,
        modifiers: ModifiersState::empty(),
        pointer: [0.0; 2],
        composing: false,
        close_requested: false,
        redraw_requested: false,
        error: None,
        epoch: std::time::Instant::now(),
    };
    event_loop.run_app(&mut host)?;
    match host.error {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

fn valid_size(size: [f64; 2]) -> bool {
    size.iter().all(|v| v.is_finite() && *v > 0.0)
}

fn window_icon(image: &UiImage) -> Result<WindowIcon, String> {
    WindowIcon::from_rgba(image.pixels().to_vec(), image.width(), image.height())
        .map_err(|error| error.to_string())
}

struct Gpu {
    drag: Option<drag::Drag>,
    clipboard: clipboard::Clipboard,
    // Drop the surface before its window.
    surface: wgpu::Surface<'static>,
    window: Arc<Window>,
    instance: wgpu::Instance,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    supports_paired_text_views: bool,
    painter: WgpuPainter,
    occluded: bool,
    last_cursor: Option<CursorShape>,
    ime_allowed: bool,
}
impl Gpu {
    fn new(
        window: Arc<Window>,
        proxy: EventLoopProxy<HostEvent>,
        parent: Option<&str>,
    ) -> AppResult<Self> {
        let knave_renderer::WindowGpu {
            instance,
            surface,
            adapter,
            device,
            queue,
        } = pollster::block_on(knave_renderer::window_gpu(window.clone()))?;
        let supports_paired_text_views = adapter
            .get_downlevel_capabilities()
            .flags
            .contains(wgpu::DownlevelFlags::SURFACE_VIEW_FORMATS);
        let info = adapter.get_info();
        log::info!(
            "knave-app: GPU adapter {} ({:?}, {})",
            info.name,
            info.backend,
            info.driver
        );
        let size = window.inner_size();
        let mut config = surface
            .get_default_config(&adapter, size.width.max(1), size.height.max(1))
            .ok_or("surface has no supported configuration")?;
        config.format = surface
            .get_capabilities(&adapter)
            .formats
            .into_iter()
            .find(|f| f.is_srgb())
            .ok_or("surface has no sRGB format")?;
        if supports_paired_text_views {
            config.view_formats = vec![
                WgpuPainter::paired_text_format(config.format)
                    .ok_or("sRGB surface has no compatible Unorm text view format")?,
            ];
        }
        let painter = WgpuPainter::new(&device, &queue, config.format)?;
        surface.configure(&device, &config);
        let clipboard = clipboard::Clipboard::new(&window)?;
        Ok(Self {
            drag: drag::Drag::new(&window, proxy, parent),
            clipboard,
            surface,
            window,
            instance,
            device,
            queue,
            config,
            supports_paired_text_views,
            painter,
            occluded: false,
            last_cursor: None,
            ime_allowed: false,
        })
    }
    fn resize(&mut self) {
        let size = self.window.inner_size();
        if size.width > 0 && size.height > 0 {
            self.config.width = size.width;
            self.config.height = size.height;
            self.surface.configure(&self.device, &self.config);
        }
    }
    fn layout(&mut self, scene: &mut Scene) {
        let size = self
            .window
            .inner_size()
            .to_logical::<f32>(self.window.scale_factor());
        scene.layout([size.width, size.height], &mut self.painter);
    }
    fn draw(&mut self, scene: &mut Scene, overlay: Vec<DisplayCommand>) -> AppResult {
        let size = self.window.inner_size();
        if size.width == 0 || size.height == 0 {
            return Ok(());
        }
        let mut reconfigure = false;
        let frame = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(frame) => frame,
            wgpu::CurrentSurfaceTexture::Suboptimal(frame) => {
                reconfigure = true;
                frame
            }
            wgpu::CurrentSurfaceTexture::Outdated => {
                self.resize();
                self.window.request_redraw();
                return Ok(());
            }
            wgpu::CurrentSurfaceTexture::Lost => {
                self.surface = self.instance.create_surface(self.window.clone())?;
                self.resize();
                self.window.request_redraw();
                return Ok(());
            }
            wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded => {
                return Ok(());
            }
            wgpu::CurrentSurfaceTexture::Validation => {
                return Err("surface acquisition validation failed".into());
            }
        };
        let scale = self.window.scale_factor() as f32;
        let logical = size.to_logical::<f32>(scale as f64);
        let mut list = scene
            .display_list([logical.width, logical.height], &mut self.painter)
            .clone();
        if !overlay.is_empty() {
            let at = scene.overlay_start().min(list.commands.len());
            list.commands.splice(at..at, overlay);
        }
        scale_list(&mut list, scale);
        let view = frame.texture.create_view(&Default::default());
        let opaque_root = list.clear_color.alpha == u8::MAX;
        let text_view = (opaque_root && self.supports_paired_text_views).then(|| {
            frame.texture.create_view(&wgpu::TextureViewDescriptor {
                format: WgpuPainter::paired_text_format(self.config.format),
                ..Default::default()
            })
        });
        let mut encoder = self.device.create_command_encoder(&Default::default());
        let [r, g, b, a] = list.clear_color.to_linear_rgba();
        {
            let _clear = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("knave-app-clear"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: r.into(),
                            g: g.into(),
                            b: b.into(),
                            a: a.into(),
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
        }
        if let Some(text_view) = &text_view {
            self.painter.encode_targets(
                &self.device,
                &self.queue,
                &mut encoder,
                &view,
                text_view,
                (size.width, size.height),
                &list,
            )?;
        } else {
            self.painter.encode(
                &self.device,
                &self.queue,
                &mut encoder,
                &view,
                (size.width, size.height),
                &list,
            )?;
        }
        self.queue.submit([encoder.finish()]);
        self.window.pre_present_notify();
        self.queue.present(frame);
        if reconfigure {
            self.resize();
        }
        Ok(())
    }
}

fn scale_list(list: &mut knave_ui::DisplayList, scale: f32) {
    let scaling = Transform2D::scale(scale, scale);
    for command in &mut list.commands {
        if matches!(
            command,
            DisplayCommand::BeginOpacity { .. } | DisplayCommand::EndOpacity
        ) {
            continue;
        }
        let (transform, clip) = match command {
            DisplayCommand::Shape {
                transform, clip, ..
            }
            | DisplayCommand::Image {
                transform, clip, ..
            }
            | DisplayCommand::Text {
                transform, clip, ..
            }
            | DisplayCommand::RichText {
                transform, clip, ..
            } => (transform, clip),
            DisplayCommand::BeginOpacity { .. } | DisplayCommand::EndOpacity => unreachable!(),
            _ => continue,
        };
        *transform = scaling.compose(*transform);
        *clip = clip.map(|rect| scaling.transform_rect_bounds(rect));
    }
}

struct Host<A> {
    #[cfg(target_os = "linux")]
    desktop_watcher: Option<theme::DesktopWatcher>,
    #[cfg(target_os = "linux")]
    watcher: Option<theme::Watcher>,
    #[cfg(target_os = "linux")]
    theme_provider: Option<Arc<dyn ThemeProvider>>,
    proxy: EventLoopProxy<HostEvent>,
    epoch: std::time::Instant,
    title: String,
    options: WindowOptions,
    app: A,
    gpu: Option<Gpu>,
    modifiers: ModifiersState,
    pointer: [f32; 2],
    composing: bool,
    close_requested: bool,
    redraw_requested: bool,
    error: Option<Box<dyn Error>>,
}
impl<A: Application> Host<A> {
    fn with_context<T>(
        &mut self,
        f: impl FnOnce(&mut A, &mut WgpuPainter, &mut AppContext<'_>) -> AppResult<T>,
    ) -> AppResult<Option<T>> {
        let Some(gpu) = &mut self.gpu else {
            return Ok(None);
        };
        let mut ctx = AppContext {
            backend: ContextBackend::Live {
                window: &gpu.window,
                clipboard: &mut gpu.clipboard,
                proxy: &self.proxy,
                title: &mut self.title,
                close_requested: &mut self.close_requested,
                redraw_requested: &mut self.redraw_requested,
            },
        };
        f(&mut self.app, &mut gpu.painter, &mut ctx).map(Some)
    }

    #[cfg(target_os = "linux")]
    fn watcher_selection(
        &mut self,
    ) -> Result<Option<(knave_ui::toolkit::ThemePolicy, bool)>, Box<dyn Error>> {
        let Some(provider) = &self.theme_provider else {
            return Ok(None);
        };
        let selection = provider.load().map_err(std::io::Error::other)?;
        let policy = selection.policy;
        let changed = theme::apply(self.app.scene(), &selection)?;
        Ok(Some((policy, changed)))
    }

    /// Lay out the latest scene, dispatch input, and run the post-action hook.
    fn input(&mut self, input: Input) -> AppResult<bool> {
        let Some(gpu) = &mut self.gpu else {
            return Ok(false);
        };
        // Hit testing must see the latest layout, including resize and action mutations.
        gpu.layout(self.app.scene());
        if matches!(
            input,
            Input::PointerDown(_)
                | Input::PointerMove(_)
                | Input::PointerUp(_)
                | Input::Scroll { .. }
        ) && self
            .with_context(|app, _, ctx| app.pointer(&input, ctx))?
            .unwrap_or(false)
        {
            self.sync(true);
            return Ok(true);
        }
        let Some(gpu) = &mut self.gpu else {
            return Ok(false);
        };
        let result = self.app.scene().event(input);
        if let Some(action) = result.action {
            let clipboard_result = match &action {
                Action::Copy(text) | Action::Cut { copied: text, .. } => {
                    gpu.clipboard.store(text.clone()).map(|()| None)
                }
                Action::RequestPaste(target) => gpu.clipboard.load().map(|text| {
                    Some(Input::PasteTo {
                        target: *target,
                        text,
                    })
                }),
                _ => Ok(None),
            };
            match clipboard_result {
                Ok(Some(input)) => {
                    self.input(input)?;
                }
                Ok(None) => {}
                Err(error) => self.app.clipboard_error(error.as_ref()),
            }
            self.with_context(|app, painter, ctx| {
                app.action(action, ctx)?;
                app.after_action(painter, ctx)
            })?;
        }
        self.sync(true);
        Ok(result.handled)
    }

    fn sync(&mut self, redraw: bool) {
        let Some(gpu) = &mut self.gpu else {
            return;
        };
        gpu.layout(self.app.scene());
        let scene = self.app.scene();
        let cursor = scene.cursor();
        if gpu.last_cursor != Some(cursor) {
            gpu.window.set_cursor_visible(cursor != CursorShape::Hidden);
            gpu.window.set_cursor(cursor_icon(cursor));
            gpu.last_cursor = Some(cursor);
        }
        let state = scene.text_input_state();
        if gpu.ime_allowed != state.is_some() {
            gpu.ime_allowed = state.is_some();
            gpu.window.set_ime_allowed(gpu.ime_allowed);
        }
        if let Some(state) = state {
            gpu.window
                .set_ime_purpose(if state.purpose == TextPurpose::Password {
                    winit::window::ImePurpose::Password
                } else {
                    winit::window::ImePurpose::Normal
                });
            let r = state.cursor_rectangle;
            gpu.window.set_ime_cursor_area(
                LogicalPosition::new(r.x, r.y),
                LogicalSize::new(r.width, r.height),
            );
        }
        let size = gpu.window.inner_size();
        if (redraw || self.redraw_requested)
            && !gpu.occluded
            && size.width > 0
            && size.height > 0
            && (self.redraw_requested || scene.needs_frame())
        {
            gpu.window.request_redraw();
        }
    }

    fn advance_scene(&mut self) -> AppResult {
        let actions = self.app.scene().advance(self.epoch.elapsed());
        for action in actions {
            self.with_context(|app, painter, ctx| {
                app.action(action, ctx)?;
                app.after_action(painter, ctx)
            })?;
        }
        Ok(())
    }

    /// Apply elapsed scene actions before handling a native window event.
    fn event(&mut self, event_loop: &ActiveEventLoop, event: WindowEvent) -> AppResult {
        self.advance_scene()?;
        if self.close_requested {
            event_loop.exit();
            return Ok(());
        }
        match event {
            WindowEvent::CloseRequested => {
                let allow_close = self
                    .with_context(|app, _, ctx| app.close_requested(ctx))?
                    .unwrap_or(true);
                if allow_close || self.close_requested {
                    event_loop.exit();
                }
            }
            WindowEvent::Destroyed => event_loop.exit(),
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
                if let Some(gpu) = &mut self.gpu {
                    gpu.resize();
                    gpu.window.request_redraw();
                }
                self.with_context(|app, _, ctx| app.resized(ctx))?;
                self.sync(true);
            }
            WindowEvent::RedrawRequested => {
                self.redraw_requested = false;
                if let Some(gpu) = &mut self.gpu {
                    let overlay = self.app.overlay();
                    gpu.draw(self.app.scene(), overlay)?;
                }
                self.sync(false);
            }
            WindowEvent::Occluded(occluded) => {
                if let Some(gpu) = &mut self.gpu {
                    gpu.occluded = occluded;
                    if !occluded {
                        gpu.window.request_redraw();
                    }
                }
            }
            WindowEvent::Focused(focused) => {
                if !focused {
                    self.modifiers = ModifiersState::empty();
                    self.app.modifiers_changed(KeyModifiers::default());
                    self.composing = false;
                }
                self.input(if focused {
                    Input::FocusGained
                } else {
                    Input::FocusLost
                })?;
            }
            WindowEvent::ModifiersChanged(modifiers) => {
                self.modifiers = modifiers.state();
                self.app.modifiers_changed(KeyModifiers {
                    shift: self.modifiers.shift_key(),
                    control: self.modifiers.control_key(),
                    alt: self.modifiers.alt_key(),
                    logo: self.modifiers.super_key(),
                });
            }
            WindowEvent::CursorMoved { position, .. } => {
                let scale = self.gpu.as_ref().map_or(1.0, |g| g.window.scale_factor());
                let p = position.to_logical::<f32>(scale);
                self.pointer = [p.x, p.y];
                self.input(Input::PointerMove(self.pointer))?;
                if let Some(gpu) = self.gpu.as_mut() {
                    let dim = gpu.window.inner_size().to_logical::<f32>(scale);
                    let icon = self
                        .app
                        .scene()
                        .drag_preview()
                        .and_then(|(_, image)| image.cloned());
                    if (p.x < 0. || p.y < 0. || p.x >= dim.width || p.y >= dim.height)
                        && let Some(source) = self.app.scene().dragging()
                        && let Some((bytes, flags)) = self.app.drag_uris(source)
                        && gpu
                            .drag
                            .as_mut()
                            .is_some_and(|d| d.begin(bytes, flags, icon.as_ref()))
                    {
                        self.input(Input::Cancel)?;
                    }
                }
            }
            WindowEvent::CursorLeft { .. } => {
                self.input(Input::PointerLeave)?;
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Right,
                ..
            } => {
                self.input(Input::ContextMenu(self.pointer))?;
            }
            WindowEvent::MouseInput {
                state,
                button: MouseButton::Left,
                ..
            } => {
                self.input(if state.is_pressed() {
                    Input::PointerDown(self.pointer)
                } else {
                    Input::PointerUp(self.pointer)
                })?;
            }
            WindowEvent::MouseWheel { delta, .. } => {
                let scale = self.gpu.as_ref().map_or(1.0, |g| g.window.scale_factor());
                let delta = scroll_delta(delta, scale);
                self.input(Input::Scroll {
                    position: self.pointer,
                    delta,
                })?;
            }
            WindowEvent::DroppedFile(path) => {
                self.with_context(|app, painter, ctx| {
                    app.file_dropped(path, ctx)?;
                    app.after_action(painter, ctx)
                })?;
                self.sync(true);
            }
            WindowEvent::Ime(ime) => match ime {
                Ime::Enabled => {}
                Ime::Disabled => {
                    self.composing = false;
                    self.input(Input::Preedit(String::new()))?;
                }
                Ime::Preedit(text, _) => {
                    self.composing = !text.is_empty();
                    self.input(Input::Preedit(text))?;
                }
                Ime::Commit(text) => {
                    self.composing = false;
                    self.input(Input::Text(text))?;
                }
            },
            WindowEvent::KeyboardInput {
                event,
                is_synthetic: false,
                ..
            } => {
                let translated = translate_key(&event.logical_key);
                let modifiers = KeyModifiers {
                    shift: self.modifiers.shift_key(),
                    control: self.modifiers.control_key(),
                    alt: self.modifiers.alt_key(),
                    logo: self.modifiers.super_key(),
                };
                let scene_handled = self.input(Input::Key {
                    key: translated,
                    pressed: event.state.is_pressed(),
                    repeat: event.repeat,
                    modifiers,
                })?;
                let mut app_handled = false;
                if !scene_handled && !self.close_requested {
                    let key_event = KeyEvent {
                        key: translated,
                        pressed: event.state.is_pressed(),
                        repeat: event.repeat,
                        modifiers,
                        text: event.text.as_ref().map(|text| text.to_string()),
                    };
                    app_handled = self
                        .with_context(|app, painter, ctx| {
                            let handled = app.key_event(&key_event, ctx)?;
                            if handled {
                                app.after_action(painter, ctx)?;
                            }
                            Ok(handled)
                        })?
                        .unwrap_or(false);
                    if app_handled {
                        self.sync(true);
                    }
                }
                if !app_handled
                    && !self.close_requested
                    && event.state == ElementState::Pressed
                    && !self.composing
                    && !self.modifiers.control_key()
                    && !self.modifiers.super_key()
                    && let Some(text) = event.text
                {
                    let text: String = text.chars().filter(|c| !c.is_control()).collect();
                    if !text.is_empty() {
                        self.input(Input::Text(text))?;
                    }
                }
            }
            _ => {}
        }
        if self.close_requested {
            event_loop.exit();
        }
        Ok(())
    }
    fn fail(&mut self, event_loop: &ActiveEventLoop, error: Box<dyn Error>) {
        self.error = Some(error);
        event_loop.exit();
    }
}
impl<A: Application> ApplicationHandler<HostEvent> for Host<A> {
    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: HostEvent) {
        match event {
            #[cfg(target_os = "linux")]
            HostEvent::DesktopTheme => {
                if let Some(watcher) = &self.desktop_watcher {
                    let scheme = *watcher.scheme.lock().unwrap();
                    if let Some(scheme) = scheme {
                        let mut policy = self.app.scene().theme_policy();
                        if policy.scheme != scheme {
                            policy.scheme = scheme;
                            if let Err(error) = self.app.scene().set_theme(scheme) {
                                self.fail(event_loop, Box::new(error));
                                return;
                            }
                            if let Err(error) = self.app.theme_policy_changed(policy) {
                                self.fail(event_loop, error);
                                return;
                            }
                            if let Err(error) = self
                                .with_context(|app, painter, ctx| app.refresh_theme(painter, ctx))
                            {
                                self.fail(event_loop, error);
                                return;
                            }
                            self.sync(true);
                        }
                    }
                }
            }
            #[cfg(target_os = "linux")]
            HostEvent::ThemeFile => {
                if let Some(watcher) = &self.watcher {
                    watcher
                        .pending
                        .store(false, std::sync::atomic::Ordering::Release);
                    match self.watcher_selection() {
                        Ok(Some((policy, true))) => {
                            if let Err(error) = self.app.theme_policy_changed(policy) {
                                self.fail(event_loop, error);
                                return;
                            }
                            if let Err(error) = self
                                .with_context(|app, painter, ctx| app.refresh_theme(painter, ctx))
                            {
                                self.fail(event_loop, error);
                                return;
                            }
                        }
                        Ok(Some((_, false))) | Ok(None) => {}
                        Err(error) => log::warn!("theme: {error}"),
                    }
                    self.sync(true);
                }
            }
            #[cfg(not(target_os = "linux"))]
            HostEvent::DesktopTheme | HostEvent::ThemeFile => {}
            HostEvent::DragReady => {}
            HostEvent::Wake => {
                if let Err(error) = self.with_context(|app, painter, ctx| app.wake(painter, ctx)) {
                    self.fail(event_loop, error);
                    return;
                }
                self.sync(true);
            }
        }
        if self.close_requested {
            event_loop.exit();
        }
    }

    /// Apply timed actions, synchronize the scene, and schedule the next wakeup.
    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if self.gpu.is_none() {
            return;
        }
        let mut reading = false;
        if let Some(d) = self.gpu.as_mut().and_then(|g| g.drag.as_mut()) {
            let drops = d.poll();
            reading = d.reading();
            for (bytes, private, point) in drops {
                if let Err(e) =
                    self.with_context(|app, _, ctx| app.drop_uris(bytes, private, point, ctx))
                {
                    self.fail(event_loop, e);
                    return;
                }
            }
        }
        if let Err(error) = self.advance_scene() {
            self.fail(event_loop, error);
            return;
        }
        if self.close_requested {
            event_loop.exit();
            return;
        }
        self.sync(true);
        if reading {
            event_loop.set_control_flow(ControlFlow::WaitUntil(
                std::time::Instant::now() + std::time::Duration::from_millis(16),
            ));
            return;
        }
        event_loop.set_control_flow(
            self.app
                .scene()
                .next_wakeup()
                .map_or(ControlFlow::Wait, |delay| {
                    ControlFlow::WaitUntil(std::time::Instant::now() + delay)
                }),
        );
    }

    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.gpu.is_some() {
            return;
        }
        let result = (|| {
            let mut attributes = Window::default_attributes()
                .with_title(&self.title)
                .with_inner_size(LogicalSize::new(self.options.size[0], self.options.size[1]))
                .with_resizable(self.options.resizable)
                .with_maximized(self.options.maximized)
                .with_decorations(self.options.decorations);
            if let Some([w, h]) = self.options.min_size {
                attributes = attributes.with_min_inner_size(LogicalSize::new(w, h));
            }
            if let Some([w, h]) = self.options.max_size {
                attributes = attributes.with_max_inner_size(LogicalSize::new(w, h));
            }
            if let Some(icon) = &self.options.icon {
                attributes = attributes.with_window_icon(Some(window_icon(icon)?));
            }
            #[cfg(target_os = "linux")]
            let attributes = {
                use winit::platform::wayland::{
                    ActiveEventLoopExtWayland, WindowAttributesExtWayland,
                };
                use winit::platform::x11::{ActiveEventLoopExtX11, WindowAttributesExtX11};
                if let Some(app_id) = self.options.app_id.as_deref().or_else(|| self.app.app_id()) {
                    if event_loop.is_wayland() {
                        WindowAttributesExtWayland::with_name(attributes, app_id, "")
                    } else if event_loop.is_x11() {
                        WindowAttributesExtX11::with_name(attributes, app_id, app_id)
                    } else {
                        attributes
                    }
                } else {
                    attributes
                }
            };
            let parent = self.options.portal_parent.as_ref();
            let x11 = parent
                .and_then(|(id, modal)| parent::xid(id).map(|id| (id, *modal)))
                .filter(|_| winit::platform::x11::ActiveEventLoopExtX11::is_x11(event_loop));
            let window =
                Arc::new(event_loop.create_window(attributes.with_visible(x11.is_none()))?);
            if let Some((id, modal)) = x11 {
                let _ = parent::attach_x11(&window, id, modal);
                window.set_visible(true);
            }
            let mut gpu = Gpu::new(window, self.proxy.clone(), parent.map(|p| p.0.as_str()))?;
            {
                let mut ctx = AppContext {
                    backend: ContextBackend::Live {
                        window: &gpu.window,
                        clipboard: &mut gpu.clipboard,
                        proxy: &self.proxy,
                        title: &mut self.title,
                        close_requested: &mut self.close_requested,
                        redraw_requested: &mut self.redraw_requested,
                    },
                };
                self.app.ready(&mut gpu.painter, &mut ctx)?;
            }
            gpu.window.request_redraw();
            self.gpu = Some(gpu);
            self.sync(true);
            Ok(())
        })();
        if let Err(error) = result {
            self.fail(event_loop, error);
            return;
        }
        if self.close_requested {
            event_loop.exit();
        }
    }
    fn suspended(&mut self, _: &ActiveEventLoop) {
        self.app.scene().event(Input::FocusLost);
        self.gpu = None;
        self.composing = false;
        self.modifiers = ModifiersState::empty();
        self.app.modifiers_changed(KeyModifiers::default());
    }
    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        if self.gpu.as_ref().is_none_or(|g| g.window.id() != id) {
            return;
        }
        if let Err(error) = self.event(event_loop, event) {
            self.fail(event_loop, error);
        }
    }
}
// Winit reports content motion; Scene expects movement of the scroll offset.
// Natural scrolling has already been applied by the platform. Do not invert it again.
fn scroll_delta(delta: MouseScrollDelta, scale: f64) -> [f32; 2] {
    match delta {
        MouseScrollDelta::LineDelta(x, y) => [-x * 40.0, -y * 40.0],
        MouseScrollDelta::PixelDelta(position) => {
            let logical = position.to_logical::<f32>(scale);
            [-logical.x, -logical.y]
        }
    }
}

fn translate_key(key: &NativeKey) -> Key {
    match key {
        NativeKey::Named(named) => match named {
            NamedKey::Tab => Key::Tab,
            NamedKey::Enter => Key::Enter,
            NamedKey::Space => Key::Space,
            NamedKey::Escape => Key::Escape,
            NamedKey::ArrowLeft => Key::Left,
            NamedKey::ArrowRight => Key::Right,
            NamedKey::ArrowUp => Key::Up,
            NamedKey::ArrowDown => Key::Down,
            NamedKey::Home => Key::Home,
            NamedKey::End => Key::End,
            NamedKey::PageUp => Key::PageUp,
            NamedKey::PageDown => Key::PageDown,
            NamedKey::Insert => Key::Insert,
            NamedKey::Backspace => Key::Backspace,
            NamedKey::Delete => Key::Delete,
            NamedKey::ContextMenu => Key::ContextMenu,
            NamedKey::F1 => Key::F1,
            NamedKey::F2 => Key::F2,
            NamedKey::F3 => Key::F3,
            NamedKey::F4 => Key::F4,
            NamedKey::F5 => Key::F5,
            NamedKey::F6 => Key::F6,
            NamedKey::F7 => Key::F7,
            NamedKey::F8 => Key::F8,
            NamedKey::F9 => Key::F9,
            NamedKey::F10 => Key::F10,
            NamedKey::F11 => Key::F11,
            NamedKey::F12 => Key::F12,
            _ => Key::Other,
        },
        NativeKey::Character(text) => {
            if text == " " {
                Key::Space
            } else {
                let mut chars = text.chars();
                match (chars.next(), chars.next()) {
                    (Some(c), None) => Key::char(c),
                    _ => Key::Other,
                }
            }
        }
        _ => Key::Other,
    }
}
fn cursor_icon(cursor: CursorShape) -> CursorIcon {
    match cursor {
        CursorShape::Default | CursorShape::Hidden => CursorIcon::Default,
        CursorShape::Pointer => CursorIcon::Pointer,
        CursorShape::Text => CursorIcon::Text,
        CursorShape::EwResize => CursorIcon::EwResize,
        CursorShape::NsResize => CursorIcon::NsResize,
        CursorShape::Grab => CursorIcon::Grab,
        CursorShape::Grabbing => CursorIcon::Grabbing,
        CursorShape::NotAllowed => CursorIcon::NotAllowed,
        CursorShape::Move => CursorIcon::Move,
        CursorShape::NwseResize => CursorIcon::NwseResize,
        CursorShape::NeswResize => CursorIcon::NeswResize,
        CursorShape::Crosshair => CursorIcon::Crosshair,
        CursorShape::Wait => CursorIcon::Wait,
        CursorShape::Progress => CursorIcon::Progress,
        _ => CursorIcon::Default,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use knave_ui::{Color, DisplayList, Rect, TextStyle};

    #[test]
    fn fractional_dpi_scales_transform_and_output_clip_together() {
        let mut list = DisplayList {
            revision: 1,
            clear_color: Color::BACKGROUND,
            commands: vec![DisplayCommand::Text {
                bounds: Rect::new(0.0, 0.0, 100.0, 20.0),
                text: "HiDPI".into(),
                style: TextStyle::default(),
                transform: Transform2D::translation(12.0, 8.0),
                clip: Some(Rect::new(10.0, 5.0, 80.0, 20.0)),
            }],
        };
        scale_list(&mut list, 1.5);
        let DisplayCommand::Text {
            transform,
            clip,
            bounds,
            ..
        } = &list.commands[0]
        else {
            panic!()
        };
        assert_eq!(
            *transform,
            Transform2D::scale(1.5, 1.5).compose(Transform2D::translation(12.0, 8.0))
        );
        assert_eq!(*clip, Some(Rect::new(15.0, 7.5, 120.0, 30.0)));
        assert_eq!(*bounds, Rect::new(0.0, 0.0, 100.0, 20.0));
    }

    #[test]
    fn scroll_conversion_preserves_platform_direction_and_logical_distance() {
        use winit::dpi::PhysicalPosition;
        // Conventional wheel down and its platform-inverted counterpart.
        assert_eq!(
            scroll_delta(MouseScrollDelta::LineDelta(0.0, -1.0), 2.0),
            [0.0, 40.0]
        );
        assert_eq!(
            scroll_delta(MouseScrollDelta::LineDelta(0.0, 1.0), 2.0),
            [0.0, -40.0]
        );
        // Smooth input is physical pixels in winit, logical offsets in Scene.
        assert_eq!(
            scroll_delta(
                MouseScrollDelta::PixelDelta(PhysicalPosition::new(-30.0, -60.0)),
                1.5
            ),
            [20.0, 40.0]
        );
        assert_eq!(
            scroll_delta(
                MouseScrollDelta::PixelDelta(PhysicalPosition::new(30.0, 60.0)),
                1.5
            ),
            [-20.0, -40.0]
        );
    }

    #[test]
    fn platform_wheel_down_advances_content_and_reverse_restores_it() {
        struct NoText;
        impl TextMeasurer for NoText {
            fn measure(&mut self, _: &str, _: &TextStyle, _: f32) -> TextLayout {
                panic!("no text in scene")
            }
            fn measure_spans(
                &mut self,
                _: &[knave_ui::TextSpan],
                _: &TextStyle,
                _: f32,
            ) -> TextLayout {
                panic!("no text in scene")
            }
        }
        let mut scene = Scene::new(
            Element::new(0, Widget::Scroll)
                .layout(Layout {
                    height: Length::Fill,
                    ..Default::default()
                })
                .children(vec![Element::new(1, Widget::Panel).layout(Layout {
                    height: Length::Px(300.0),
                    ..Default::default()
                })]),
        )
        .unwrap();
        scene.layout([200.0, 100.0], &mut NoText);
        let initial = scene.bounds(ElementId(1)).unwrap().y;
        scene.event(Input::Scroll {
            position: [20.0, 20.0],
            delta: scroll_delta(MouseScrollDelta::LineDelta(0.0, -1.0), 1.0),
        });
        scene.layout([200.0, 100.0], &mut NoText);
        assert_eq!(scene.bounds(ElementId(1)).unwrap().y, initial - 40.0);
        scene.event(Input::Scroll {
            position: [20.0, 20.0],
            delta: scroll_delta(MouseScrollDelta::LineDelta(0.0, 1.0), 1.0),
        });
        scene.layout([200.0, 100.0], &mut NoText);
        assert_eq!(scene.bounds(ElementId(1)).unwrap().y, initial);
    }

    #[test]
    fn logical_keys_preserve_shifted_clipboard_shortcuts_and_space() {
        assert_eq!(
            translate_key(&NativeKey::Character("C".into())),
            Key::Character('c')
        );
        assert_eq!(translate_key(&NativeKey::Character(" ".into())), Key::Space);
        assert_eq!(
            translate_key(&NativeKey::Named(NamedKey::ArrowLeft)),
            Key::Left
        );
        assert_eq!(
            translate_key(&NativeKey::Named(NamedKey::PageUp)),
            Key::PageUp
        );
        assert_eq!(
            translate_key(&NativeKey::Named(NamedKey::PageDown)),
            Key::PageDown
        );
        assert_eq!(
            translate_key(&NativeKey::Named(NamedKey::Insert)),
            Key::Insert
        );
        assert_eq!(translate_key(&NativeKey::Named(NamedKey::F1)), Key::F1);
        assert_eq!(translate_key(&NativeKey::Named(NamedKey::F12)), Key::F12);
        assert_eq!(
            translate_key(&NativeKey::Character("é".into())),
            Key::Character('é')
        );
        assert_eq!(
            translate_key(&NativeKey::Character("ab".into())),
            Key::Other
        );
    }

    #[test]
    fn window_options_validate_bounds_and_invalid_dimensions() {
        assert!(
            WindowOptions::new("Valid", [800.0, 600.0])
                .validate()
                .is_ok()
        );
        assert!(
            WindowOptions::new("Bounded", [800.0, 600.0])
                .min_size([400.0, 300.0])
                .max_size([1600.0, 1200.0])
                .validate()
                .is_ok()
        );
        assert!(WindowOptions::new("Bad", [0.0, 600.0]).validate().is_err());
        assert!(
            WindowOptions::new("Bad", [f64::NAN, 600.0])
                .validate()
                .is_err()
        );
        assert!(
            WindowOptions::new("Bad min", [800.0, 600.0])
                .min_size([-1.0, 100.0])
                .validate()
                .is_err()
        );
        assert!(
            WindowOptions::new("Inverted", [800.0, 600.0])
                .min_size([900.0, 300.0])
                .max_size([800.0, 600.0])
                .validate()
                .is_err()
        );
    }

    #[test]
    fn headless_context_tracks_window_state_and_clipboard() {
        let mut ctx = AppContext::headless([960.0, 640.0], 1.5);
        assert_eq!(ctx.inner_size(), [960.0, 640.0]);
        assert_eq!(ctx.scale_factor(), 1.5);
        assert!(ctx.wake_handle().is_none());

        ctx.set_title("Updated Title");
        assert_eq!(ctx.title(), "Updated Title");
        assert!(!ctx.is_close_requested());
        ctx.close();
        assert!(ctx.is_close_requested());
        assert!(!ctx.is_redraw_requested());
        ctx.request_redraw();
        assert!(ctx.is_redraw_requested());

        ctx.set_maximized(true);
        assert!(ctx.is_maximized());
        ctx.set_fullscreen(true);
        assert!(ctx.is_fullscreen());

        ctx.clipboard_store("copied".into()).unwrap();
        assert_eq!(ctx.clipboard_load().unwrap(), "copied");
    }

    #[test]
    fn key_event_shortcut_helper_matches_primary_modifier_only() {
        let mut modifiers = KeyModifiers::default();
        #[cfg(target_os = "macos")]
        {
            modifiers.logo = true;
        }
        #[cfg(not(target_os = "macos"))]
        {
            modifiers.control = true;
        }
        let press = KeyEvent {
            key: Key::Character('k'),
            pressed: true,
            repeat: false,
            modifiers,
            text: None,
        };
        assert!(press.is_shortcut(Key::Character('k')));
        assert!(!press.is_shortcut(Key::Character('q')));

        let repeated = KeyEvent {
            repeat: true,
            ..press.clone()
        };
        assert!(!repeated.is_shortcut(Key::Character('k')));

        let mut shifted = press;
        shifted.modifiers.shift = true;
        assert!(!shifted.is_shortcut(Key::Character('k')));
    }
}
