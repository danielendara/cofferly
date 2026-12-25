//! Which of the three views of the Rotunda to show. Every view edits the same entry, so the
//! choice can change on any frame without touching what has been placed.

use eframe::egui_wgpu::wgpu::DeviceType;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    /// Every pedestal as a row.
    List,
    /// The chamber in 2.5D, drawn by egui.
    Painter,
    /// The chamber in 3D, drawn with wgpu.
    Chamber,
}

impl View {
    /// The value of `COFFERLY_ROTUNDA_RENDERER`; anything else leaves the choice open.
    pub fn parse(name: &str) -> Option<Self> {
        match name.trim() {
            "list" => Some(Self::List),
            "painter" => Some(Self::Painter),
            "gpu" | "3d" => Some(Self::Chamber),
            _ => None,
        }
    }
}

/// The view to show, before the screen's own "List view" button.
///
/// `forced` is the override, `adapter` is the graphics adapter's kind or `None` without a
/// render state, `healthy` is false once our graphics resources have failed, and `simple`
/// is the parent's "Simple view" or reduced motion. The override beats every preference, but
/// nothing can draw in 3D without a healthy renderer.
pub fn select_view(
    forced: Option<View>,
    adapter: Option<DeviceType>,
    healthy: bool,
    simple: bool,
) -> View {
    let can_draw = adapter.is_some() && healthy;
    let by_default = adapter != Some(DeviceType::Cpu) && !simple;
    match forced {
        Some(View::List) => View::List,
        Some(View::Chamber) if can_draw => View::Chamber,
        None if can_draw && by_default => View::Chamber,
        _ => View::Painter,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GPU: Option<DeviceType> = Some(DeviceType::DiscreteGpu);
    const CPU: Option<DeviceType> = Some(DeviceType::Cpu);

    #[test]
    fn the_selection_table() {
        use View::{Chamber, List, Painter};
        let table = [
            // Override, adapter, healthy, simple view or reduced motion, view.
            (Some(List), GPU, true, false, List),
            (Some(List), None, false, true, List),
            (Some(Painter), GPU, true, false, Painter),
            (Some(Chamber), GPU, true, false, Chamber),
            (Some(Chamber), CPU, true, false, Chamber),
            (Some(Chamber), GPU, true, true, Chamber),
            (Some(Chamber), GPU, false, false, Painter),
            (Some(Chamber), None, true, false, Painter),
            (None, None, true, false, Painter),
            (None, CPU, true, false, Painter),
            (None, GPU, false, false, Painter),
            (None, GPU, true, true, Painter),
            (None, GPU, true, false, Chamber),
            (None, Some(DeviceType::IntegratedGpu), true, false, Chamber),
            (None, Some(DeviceType::VirtualGpu), true, false, Chamber),
            (None, Some(DeviceType::Other), true, false, Chamber),
        ];
        for (forced, adapter, healthy, simple, expected) in table {
            assert_eq!(
                select_view(forced, adapter, healthy, simple),
                expected,
                "{forced:?} {adapter:?} healthy={healthy} simple={simple}"
            );
        }
    }

    #[test]
    fn the_override_is_read_by_name() {
        assert_eq!(View::parse("list"), Some(View::List));
        assert_eq!(View::parse(" painter "), Some(View::Painter));
        assert_eq!(View::parse("gpu"), Some(View::Chamber));
        assert_eq!(View::parse("3d"), Some(View::Chamber));
        for other in ["", "GPU", "software"] {
            assert_eq!(View::parse(other), None, "{other:?}");
        }
    }
}
