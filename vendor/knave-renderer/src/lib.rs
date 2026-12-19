#![warn(missing_docs)]
//! `wgpu`-backed 2D rendering engine for [`knave_ui::DisplayList`] scenes.
//!
//! Coordinates signed-distance rounded-rectangle shapes, RGBA/SVG image
//! caching, isolated group-opacity compositing, and Cosmic Text / Glyphon text
//! layout and rendering in a single ordered pass.
//!
//! See the [Knave UI documentation site](https://knave-de.github.io/ui/overview/)
//! and the [Application Model guide](https://knave-de.github.io/ui/application-model/)
//! for architecture context, or pair with [`knave-ui`](https://docs.rs/knave-ui)
//! and [`knave-app`](https://docs.rs/knave-app).
//!
//! ```no_run
//! use knave_renderer::{WgpuPainter, WgpuRenderer, select_adapter};
//! use knave_ui::{Color, DisplayListBuilder, Rect};
//!
//! # fn demo() -> Result<(), Box<dyn std::error::Error>> {
//! let renderer = WgpuRenderer::new();
//! let adapter = pollster::block_on(select_adapter(renderer.instance(), None))?;
//! let (device, queue) = pollster::block_on(adapter.request_device(&Default::default()))?;
//! let mut painter = WgpuPainter::new(&device, &queue, wgpu::TextureFormat::Rgba8UnormSrgb)?;
//! let mut list = DisplayListBuilder::new(1, Color::BACKGROUND);
//! list.fill_rect(Rect::new(10.0, 10.0, 80.0, 32.0), Color::ACCENT);
//! let _display_list = list.finish()?;
//! # let _ = &mut painter;
//! # Ok(())
//! # }
//! ```

use std::{error::Error, fmt, sync::Arc};

mod images;
mod opacity;
mod painter;
mod shapes;
mod text;
pub use painter::{PainterError, RendererStats, WgpuPainter};

pub use knave_ui::{DisplayCommand, DisplayList, RenderCommand, RenderList};

/// Selecting a GPU adapter failed.
#[derive(Debug)]
pub struct AdapterSelectionError(String);

impl fmt::Display for AdapterSelectionError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}", self.0)
    }
}

impl Error for AdapterSelectionError {}

/// Select a rendering adapter deterministically, including CPU software adapters.
///
/// On hybrid laptops (integrated plus discrete GPU) an unconstrained
/// [`wgpu::Instance::request_adapter`] can pick the discrete GPU even though the
/// compositor composites on the integrated one; every frame then crosses GPUs
/// over PRIME and can stall the whole desktop. Selection therefore:
///
/// - honors `WGPU_ADAPTER_NAME`, `WGPU_BACKEND`, and `WGPU_POWER_PREF`; and
/// - defaults to [`wgpu::PowerPreference::LowPower`], preferring the
///   integrated GPU when one is present; and
/// - uses a compatible CPU software adapter (such as Mesa llvmpipe or lavapipe)
///   when no hardware adapter is available.
///
/// Ties keep enumeration order. The returned adapter reports its choice through
/// [`wgpu::Adapter::get_info`]; callers should log it.
pub async fn select_adapter(
    instance: &wgpu::Instance,
    compatible_surface: Option<&wgpu::Surface<'_>>,
) -> Result<wgpu::Adapter, AdapterSelectionError> {
    let power = wgpu::PowerPreference::from_env().unwrap_or(wgpu::PowerPreference::LowPower);
    let backends = wgpu::Backends::from_env().unwrap_or_default();
    let name = std::env::var("WGPU_ADAPTER_NAME")
        .ok()
        .map(|name| name.to_lowercase());

    // Try the user's requested/normal backends first. If they have no
    // compatible adapter, retry all compiled backends so Mesa software GL or
    // Vulkan drivers can provide CPU rendering even with a restrictive
    // WGPU_BACKEND setting.
    let mut candidates = instance.enumerate_adapters(backends).await;
    let requested_has_eligible = candidates.iter().any(|adapter| {
        let surface_matches =
            compatible_surface.is_none_or(|surface| adapter.is_surface_supported(surface));
        let name_matches = name
            .as_ref()
            .is_none_or(|name| adapter.get_info().name.to_lowercase().contains(name));
        surface_matches && name_matches
    });
    if !requested_has_eligible {
        candidates = instance.enumerate_adapters(wgpu::Backends::all()).await;
    }
    let mut best: Option<(i32, usize)> = None;
    for (index, adapter) in candidates.iter().enumerate() {
        if let Some(surface) = compatible_surface
            && !adapter.is_surface_supported(surface)
        {
            continue;
        }
        let info = adapter.get_info();
        if let Some(name) = &name
            && !info.name.to_lowercase().contains(name)
        {
            continue;
        }
        // Without an explicit adapter name, preserve the normal hardware
        // preference and consider CPU adapters only after hardware is absent.
        // A name match is an explicit request and may intentionally select CPU.
        if info.device_type == wgpu::DeviceType::Cpu && name.is_none() {
            continue;
        }
        let score = adapter_score(&info, power);
        if best
            .as_ref()
            .is_none_or(|(best_score, _)| score > *best_score)
        {
            best = Some((score, index));
        }
    }
    if let Some((_, index)) = best {
        return Ok(candidates.swap_remove(index));
    }

    // Prefer any CPU adapter found on the same instance as the surface.
    if let Some((_, index)) = candidates
        .iter()
        .enumerate()
        .filter(|(_, adapter)| {
            adapter.get_info().device_type == wgpu::DeviceType::Cpu
                && compatible_surface.is_none_or(|surface| adapter.is_surface_supported(surface))
        })
        .find(|(_, adapter)| {
            name.as_ref()
                .is_none_or(|name| adapter.get_info().name.to_lowercase().contains(name))
        })
        .map(|(index, adapter)| (adapter_score(&adapter.get_info(), power), index))
    {
        return Ok(candidates.swap_remove(index));
    }
    Err(AdapterSelectionError(format!(
        "no compatible adapter found for {backends:?}, including a forced software fallback; install a Mesa software driver such as llvmpipe or lavapipe"
    )))
}

/// Rendering resources initialized for a standalone window surface.
pub struct WindowGpu {
    /// Active `wgpu` instance owning the surface and adapter.
    pub instance: wgpu::Instance,
    /// Window presentation surface.
    pub surface: wgpu::Surface<'static>,
    /// Selected hardware or software GPU adapter.
    pub adapter: wgpu::Adapter,
    /// Logical device used to create pipelines and render targets.
    pub device: wgpu::Device,
    /// Submission queue associated with [`WindowGpu::device`].
    pub queue: wgpu::Queue,
}

/// Open the GPU and surface for a standalone window.
///
/// Wayland tries hardware EGL on the window's display first unless a GPU or
/// backend was explicitly selected. Other displays and failed EGL attempts
/// use the general adapter selection policy.
pub async fn window_gpu<W: wgpu::DisplayAndWindowHandle + fmt::Debug + Send + Sync + 'static>(
    window: Arc<W>,
) -> Result<WindowGpu, Box<dyn Error>> {
    #[cfg(target_os = "linux")]
    if wayland_display_first(window.as_ref())
        && let Ok(result) = surface_with_display(window.clone()).await
    {
        return Ok(result);
    }

    let instance = wgpu::Instance::default();
    let surface = instance.create_surface(window)?;
    let adapter = select_adapter(&instance, Some(&surface)).await?;
    open_window_device(instance, surface, adapter).await
}

#[cfg(target_os = "linux")]
fn wayland_display_first(window: &impl wgpu::rwh::HasDisplayHandle) -> bool {
    use wgpu::rwh::RawDisplayHandle;

    matches!(
        window.display_handle().map(|handle| handle.as_raw()),
        Ok(RawDisplayHandle::Wayland(_))
    ) && wgpu::Instance::enabled_backend_features().contains(wgpu::Backends::GL)
        && [
            "WGPU_BACKEND",
            "WGPU_ADAPTER_NAME",
            "WGPU_POWER_PREF",
            "DRI_PRIME",
            "__NV_PRIME_RENDER_OFFLOAD",
            "VK_DRIVER_FILES",
            "VK_ICD_FILENAMES",
            "VK_LOADER_DRIVERS_SELECT",
            "VK_LOADER_DRIVERS_DISABLE",
            "MESA_VK_DEVICE_SELECT",
        ]
        .iter()
        .all(|name| std::env::var_os(name).is_none())
}

#[cfg(target_os = "linux")]
async fn surface_with_display<
    W: wgpu::DisplayAndWindowHandle + fmt::Debug + Send + Sync + 'static,
>(
    window: Arc<W>,
) -> Result<WindowGpu, Box<dyn Error>> {
    // EGL can use the compositor's display without probing every Vulkan device.
    let mut descriptor =
        wgpu::InstanceDescriptor::new_with_display_handle(Box::new(window.clone()));
    descriptor.backends = wgpu::Backends::GL;
    let instance = wgpu::Instance::new(descriptor);
    let surface = instance.create_surface(window)?;
    let adapter = select_adapter(&instance, Some(&surface)).await?;
    if adapter.get_info().device_type == wgpu::DeviceType::Cpu
        || !surface
            .get_capabilities(&adapter)
            .formats
            .iter()
            .any(wgpu::TextureFormat::is_srgb)
    {
        return Err(
            AdapterSelectionError("Wayland EGL has no hardware sRGB surface".into()).into(),
        );
    }
    open_window_device(instance, surface, adapter).await
}

async fn open_window_device(
    instance: wgpu::Instance,
    surface: wgpu::Surface<'static>,
    adapter: wgpu::Adapter,
) -> Result<WindowGpu, Box<dyn Error>> {
    let (device, queue) = adapter.request_device(&Default::default()).await?;
    Ok(WindowGpu {
        instance,
        surface,
        adapter,
        device,
        queue,
    })
}

fn adapter_score(info: &wgpu::AdapterInfo, preference: wgpu::PowerPreference) -> i32 {
    match (preference, info.device_type) {
        (wgpu::PowerPreference::LowPower, wgpu::DeviceType::IntegratedGpu) => 1,
        (wgpu::PowerPreference::HighPerformance, wgpu::DeviceType::DiscreteGpu) => 1,
        (wgpu::PowerPreference::LowPower, wgpu::DeviceType::Cpu) => 0,
        (wgpu::PowerPreference::HighPerformance, wgpu::DeviceType::Cpu) => -1,
        _ => 0,
    }
}

/// Convenience wrapper owning a default [`wgpu::Instance`].
pub struct WgpuRenderer {
    instance: wgpu::Instance,
}

impl WgpuRenderer {
    /// Create a renderer holding a default `wgpu` instance.
    pub fn new() -> Self {
        Self {
            instance: wgpu::Instance::default(),
        }
    }

    /// Borrow the underlying [`wgpu::Instance`].
    pub fn instance(&self) -> &wgpu::Instance {
        &self.instance
    }
}

impl Default for WgpuRenderer {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(device_type: wgpu::DeviceType) -> wgpu::AdapterInfo {
        wgpu::AdapterInfo {
            name: "test".into(),
            vendor: 0,
            device: 0,
            device_type,
            device_pci_bus_id: String::new(),
            backend: wgpu::Backend::Vulkan,
            subgroup_min_size: 0,
            subgroup_max_size: 0,
            transient_saves_memory: None,
            limit_bucket: None,
            driver: String::new(),
            driver_info: String::new(),
        }
    }

    #[test]
    fn low_power_prefers_integrated_over_discrete() {
        assert_eq!(
            adapter_score(
                &info(wgpu::DeviceType::IntegratedGpu),
                wgpu::PowerPreference::LowPower
            ),
            1
        );
        assert_eq!(
            adapter_score(
                &info(wgpu::DeviceType::DiscreteGpu),
                wgpu::PowerPreference::LowPower
            ),
            0
        );
    }

    #[test]
    fn high_power_prefers_discrete_over_integrated() {
        assert_eq!(
            adapter_score(
                &info(wgpu::DeviceType::DiscreteGpu),
                wgpu::PowerPreference::HighPerformance
            ),
            1
        );
        assert_eq!(
            adapter_score(
                &info(wgpu::DeviceType::IntegratedGpu),
                wgpu::PowerPreference::HighPerformance
            ),
            0
        );
    }

    #[test]
    fn low_power_prefers_integrated_but_accepts_cpu_fallback() {
        assert_eq!(
            adapter_score(
                &info(wgpu::DeviceType::IntegratedGpu),
                wgpu::PowerPreference::LowPower
            ),
            1
        );
        assert_eq!(
            adapter_score(
                &info(wgpu::DeviceType::Cpu),
                wgpu::PowerPreference::LowPower
            ),
            0
        );
    }

    #[test]
    fn no_preference_scores_everything_equal() {
        assert_eq!(
            adapter_score(
                &info(wgpu::DeviceType::DiscreteGpu),
                wgpu::PowerPreference::None
            ),
            0
        );
        assert_eq!(
            adapter_score(
                &info(wgpu::DeviceType::IntegratedGpu),
                wgpu::PowerPreference::None
            ),
            0
        );
    }
}
