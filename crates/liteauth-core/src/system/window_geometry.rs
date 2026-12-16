use serde::{Deserialize, Serialize};

/// Pure integer rectangle (in physical pixels) used for monitor work areas and window geometry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RectI32 {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl RectI32 {
    pub const fn new(x: i32, y: i32, width: u32, height: u32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub fn right(self) -> i32 {
        self.x
            .saturating_add(i32::try_from(self.width).unwrap_or(i32::MAX))
    }

    pub fn bottom(self) -> i32 {
        self.y
            .saturating_add(i32::try_from(self.height).unwrap_or(i32::MAX))
    }

    pub fn intersection_area(self, other: Self) -> u64 {
        let left = self.x.max(other.x);
        let top = self.y.max(other.y);
        let right = self.right().min(other.right());
        let bottom = self.bottom().min(other.bottom());
        if right <= left || bottom <= top {
            return 0;
        }
        let w = (right - left) as u64;
        let h = (bottom - top) as u64;
        w.saturating_mul(h)
    }

    pub fn contains_point(self, px: i32, py: i32) -> bool {
        px >= self.x && px < self.right() && py >= self.y && py < self.bottom()
    }
}

/// Persisted main window bounds (physical pixels).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowGeometry {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl WindowGeometry {
    pub const fn as_rect(self) -> RectI32 {
        RectI32::new(self.x, self.y, self.width, self.height)
    }
}

/// Checks whether CLI launch arguments request silent startup directly to the system tray.
pub fn has_silent_flag<I, S>(args: I) -> bool
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    args.into_iter().skip(1).any(|arg| {
        let a = arg.as_ref().trim();
        a.eq_ignore_ascii_case("--silent") || a.eq_ignore_ascii_case("--minimized")
    })
}

/// Validates whether a runtime window position is a genuine user coordinate
/// (rejecting Windows minimized sentinel values like `-32000, -32000` or zero sizes).
pub fn is_valid_window_geometry(geo: WindowGeometry, monitors: &[RectI32]) -> bool {
    if geo.width < 100 || geo.height < 100 {
        return false;
    }
    if geo.x <= -20_000 || geo.y <= -20_000 {
        return false;
    }
    if monitors.is_empty() {
        return true;
    }
    let rect = geo.as_rect();
    monitors.iter().any(|m| {
        let overlap = rect.intersection_area(*m);
        overlap >= 60 * 60
    })
}

/// Monitor work area coupled with its DPI scale factor.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MonitorWorkArea {
    pub work_area: RectI32,
    pub scale_factor: f64,
}

/// Resolves startup geometry across heterogeneous-DPI monitors, computing logical min/default
/// dimensions against the resolved target monitor's own scale factor.
pub fn resolve_main_window_geometry_dpi(
    saved: Option<WindowGeometry>,
    monitors: &[MonitorWorkArea],
    primary: Option<MonitorWorkArea>,
    min_logical: (u32, u32),
    default_logical: (u32, u32),
) -> Option<WindowGeometry> {
    let fallback_monitor = primary.or_else(|| monitors.first().copied())?;

    if let Some(geo) = saved {
        if geo.x > -20_000 && geo.y > -20_000 && geo.width > 0 && geo.height > 0 {
            let rect = geo.as_rect();
            let best_monitor = monitors
                .iter()
                .copied()
                .map(|m| (m, rect.intersection_area(m.work_area)))
                .filter(|(_, area)| *area >= 100 * 60)
                .max_by_key(|(_, area)| *area)
                .map(|(m, _)| m);

            if let Some(target) = best_monitor {
                let scale = target.scale_factor.max(0.5);
                let min_w = (f64::from(min_logical.0) * scale).round() as u32;
                let min_h = (f64::from(min_logical.1) * scale).round() as u32;
                let width = clamp_dimension(geo.width, min_w, target.work_area.width);
                let height = clamp_dimension(geo.height, min_h, target.work_area.height);
                let max_x = target
                    .work_area
                    .right()
                    .saturating_sub(i32::try_from(width).unwrap_or(i32::MAX))
                    .max(target.work_area.x);
                let max_y = target
                    .work_area
                    .bottom()
                    .saturating_sub(i32::try_from(height).unwrap_or(i32::MAX))
                    .max(target.work_area.y);
                return Some(WindowGeometry {
                    x: geo.x.clamp(target.work_area.x, max_x),
                    y: geo.y.clamp(target.work_area.y, max_y),
                    width,
                    height,
                });
            }
        }
    }

    let scale = fallback_monitor.scale_factor.max(0.5);
    let min_w = (f64::from(min_logical.0) * scale).round() as u32;
    let min_h = (f64::from(min_logical.1) * scale).round() as u32;
    let default_w = (f64::from(default_logical.0) * scale).round() as u32;
    let default_h = (f64::from(default_logical.1) * scale).round() as u32;
    let width = clamp_dimension(default_w, min_w, fallback_monitor.work_area.width);
    let height = clamp_dimension(default_h, min_h, fallback_monitor.work_area.height);
    let x = fallback_monitor.work_area.x
        + (i32::try_from(fallback_monitor.work_area.width.saturating_sub(width)).unwrap_or(0) / 2);
    let y = fallback_monitor.work_area.y
        + (i32::try_from(fallback_monitor.work_area.height.saturating_sub(height)).unwrap_or(0)
            / 2);

    Some(WindowGeometry {
        x,
        y,
        width,
        height,
    })
}

/// Resolves the startup geometry for the main window:
/// - Restores `saved` geometry if it overlaps an active monitor's work area cleanly
/// - Clamps size and edges inside the target monitor's work area
/// - Falls back to centering on `primary` (or first active monitor) when the saved monitor
///   was disconnected or the saved rectangle is out of bounds.
pub fn resolve_main_window_geometry(
    saved: Option<WindowGeometry>,
    monitors: &[RectI32],
    primary: Option<RectI32>,
    min_size: (u32, u32),
    default_size: (u32, u32),
) -> Option<WindowGeometry> {
    let wrapped: Vec<MonitorWorkArea> = monitors
        .iter()
        .copied()
        .map(|work_area| MonitorWorkArea {
            work_area,
            scale_factor: 1.0,
        })
        .collect();
    let primary_wrapped = primary.map(|work_area| MonitorWorkArea {
        work_area,
        scale_factor: 1.0,
    });
    resolve_main_window_geometry_dpi(saved, &wrapped, primary_wrapped, min_size, default_size)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TaskbarEdge {
    Bottom,
    Top,
    Left,
    Right,
}

fn detect_taskbar_edge(work_area: RectI32, monitor_bounds: RectI32) -> TaskbarEdge {
    let bottom_gap = monitor_bounds.bottom().saturating_sub(work_area.bottom());
    let top_gap = work_area.y.saturating_sub(monitor_bounds.y);
    let left_gap = work_area.x.saturating_sub(monitor_bounds.x);
    let right_gap = monitor_bounds.right().saturating_sub(work_area.right());

    let max_gap = bottom_gap.max(top_gap).max(left_gap).max(right_gap);
    if max_gap <= 0 {
        return TaskbarEdge::Bottom;
    }
    if bottom_gap == max_gap {
        TaskbarEdge::Bottom
    } else if top_gap == max_gap {
        TaskbarEdge::Top
    } else if left_gap == max_gap {
        TaskbarEdge::Left
    } else {
        TaskbarEdge::Right
    }
}

/// Computes the physical top-left `(x, y)` for the tray quick-search popup window.
/// Adapts to taskbar docking edge (bottom/top/left/right), Windows 11 `^` tray overflow flyouts,
/// and multi-monitor/heterogeneous DPI coordinates, guaranteeing the popup never clips outside `work_area`.
pub fn compute_quick_popup_position(
    anchor: RectI32,
    cursor: (i32, i32),
    popup_size: (u32, u32),
    work_area: RectI32,
    monitor_bounds: RectI32,
    margin: i32,
) -> (i32, i32) {
    let pw = i32::try_from(popup_size.0).unwrap_or(344);
    let ph = i32::try_from(popup_size.1).unwrap_or(410);
    let has_valid_anchor = anchor.width > 0
        && anchor.height > 0
        && monitor_bounds.contains_point(
            anchor
                .x
                .saturating_add(i32::try_from(anchor.width / 2).unwrap_or(0)),
            anchor
                .y
                .saturating_add(i32::try_from(anchor.height / 2).unwrap_or(0)),
        );

    let (ref_x, ref_y, ref_w, ref_h) = if has_valid_anchor {
        (
            anchor.x,
            anchor.y,
            i32::try_from(anchor.width).unwrap_or(0),
            i32::try_from(anchor.height).unwrap_or(0),
        )
    } else {
        (cursor.0, cursor.1, 0, 0)
    };

    let center_x = ref_x.saturating_add(ref_w / 2);
    let center_y = ref_y.saturating_add(ref_h / 2);
    let edge = detect_taskbar_edge(work_area, monitor_bounds);

    // If the icon was clicked inside the Windows 11 overflow flyout (inside work_area),
    // anchor above/below the click point cleanly without overlapping the click.
    let in_overflow_flyout = work_area.contains_point(center_x, center_y);

    let (raw_x, raw_y) = if in_overflow_flyout {
        let prefer_above = center_y - ph - margin >= work_area.y;
        let y = if prefer_above {
            ref_y.saturating_sub(ph).saturating_sub(margin)
        } else {
            ref_y.saturating_add(ref_h).saturating_add(margin)
        };
        (center_x.saturating_sub(pw / 2), y)
    } else {
        match edge {
            TaskbarEdge::Bottom => (
                center_x.saturating_sub(pw / 2),
                work_area.bottom().saturating_sub(ph).saturating_sub(margin),
            ),
            TaskbarEdge::Top => (
                center_x.saturating_sub(pw / 2),
                work_area.y.saturating_add(margin),
            ),
            TaskbarEdge::Left => (
                work_area.x.saturating_add(margin),
                center_y.saturating_sub(ph / 2),
            ),
            TaskbarEdge::Right => (
                work_area.right().saturating_sub(pw).saturating_sub(margin),
                center_y.saturating_sub(ph / 2),
            ),
        }
    };

    let min_x = work_area.x.saturating_add(margin);
    let max_x = work_area
        .right()
        .saturating_sub(pw)
        .saturating_sub(margin)
        .max(work_area.x);
    let min_y = work_area.y.saturating_add(margin);
    let max_y = work_area
        .bottom()
        .saturating_sub(ph)
        .saturating_sub(margin)
        .max(work_area.y);

    let clamped_x = if min_x <= max_x {
        raw_x.clamp(min_x, max_x)
    } else {
        work_area.x
    };
    let clamped_y = if min_y <= max_y {
        raw_y.clamp(min_y, max_y)
    } else {
        work_area.y
    };

    (clamped_x, clamped_y)
}

fn clamp_dimension(value: u32, min_val: u32, max_val: u32) -> u32 {
    if max_val <= min_val {
        max_val.max(1)
    } else {
        value.clamp(min_val, max_val)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_silent_cli_flags_case_insensitively() {
        assert!(!has_silent_flag(["liteauth.exe"]));
        assert!(has_silent_flag(["liteauth.exe", "--silent"]));
        assert!(has_silent_flag(["liteauth.exe", "--SILENT"]));
        assert!(has_silent_flag(["liteauth.exe", "--minimized"]));
        assert!(!has_silent_flag(["--silent"])); // argv[0] is binary path
    }

    #[test]
    fn restores_valid_main_window_and_falls_back_when_secondary_monitor_disconnected() {
        let primary = RectI32::new(0, 0, 1920, 1040);
        let secondary = RectI32::new(1920, 0, 2560, 1400);

        // Saved on secondary while both connected -> restored cleanly
        let saved_on_secondary = WindowGeometry {
            x: 2100,
            y: 120,
            width: 420,
            height: 700,
        };
        let restored = resolve_main_window_geometry(
            Some(saved_on_secondary),
            &[primary, secondary],
            Some(primary),
            (340, 480),
            (380, 640),
        )
        .unwrap();
        assert_eq!(restored, saved_on_secondary);

        // Secondary disconnected -> falls back to centered on primary
        let fallback = resolve_main_window_geometry(
            Some(saved_on_secondary),
            &[primary],
            Some(primary),
            (340, 480),
            (380, 640),
        )
        .unwrap();
        assert_eq!(fallback.width, 380);
        assert_eq!(fallback.height, 640);
        assert_eq!(fallback.x, (1920 - 380) / 2);
        assert_eq!(fallback.y, (1040 - 640) / 2);

        // Windows minimized sentinel (-32000, -32000) -> rejected and centered on primary
        let minimized = WindowGeometry {
            x: -32000,
            y: -32000,
            width: 380,
            height: 640,
        };
        assert!(!is_valid_window_geometry(minimized, &[primary]));
        let recovered = resolve_main_window_geometry(
            Some(minimized),
            &[primary],
            Some(primary),
            (340, 480),
            (380, 640),
        )
        .unwrap();
        assert_eq!(recovered.x, (1920 - 380) / 2);

        // Heterogeneous DPI: 200% primary + 100% secondary should NOT enlarge a 100% window to 200% min_size
        let primary_200 = MonitorWorkArea {
            work_area: RectI32::new(0, 0, 3840, 2080),
            scale_factor: 2.0,
        };
        let secondary_100 = MonitorWorkArea {
            work_area: RectI32::new(3840, 0, 1920, 1040),
            scale_factor: 1.0,
        };
        let saved_on_100 = WindowGeometry {
            x: 4000,
            y: 100,
            width: 380,
            height: 640,
        };
        let dpi_restored = resolve_main_window_geometry_dpi(
            Some(saved_on_100),
            &[primary_200, secondary_100],
            Some(primary_200),
            (340, 480),
            (380, 640),
        )
        .unwrap();
        assert_eq!(dpi_restored, saved_on_100);
    }

    #[test]
    fn popup_position_adapts_to_all_four_taskbar_edges_and_overflow_and_negative_monitor() {
        let popup = (344, 410);
        let margin = 8;

        // 1. Bottom taskbar (1920x1080, taskbar 40px at bottom)
        let bounds = RectI32::new(0, 0, 1920, 1080);
        let work_bottom = RectI32::new(0, 0, 1920, 1040);
        let (x, y) = compute_quick_popup_position(
            RectI32::new(1780, 1044, 32, 32),
            (1796, 1060),
            popup,
            work_bottom,
            bounds,
            margin,
        );
        assert!(x >= work_bottom.x && x + 344 <= work_bottom.right());
        assert_eq!(y, 1040 - 410 - margin);

        // 2. Top taskbar
        let work_top = RectI32::new(0, 40, 1920, 1040);
        let (x, y) = compute_quick_popup_position(
            RectI32::new(1780, 4, 32, 32),
            (1796, 20),
            popup,
            work_top,
            bounds,
            margin,
        );
        assert!(x >= work_top.x && x + 344 <= work_top.right());
        assert_eq!(y, 40 + margin);

        // 3. Left taskbar
        let work_left = RectI32::new(64, 0, 1856, 1080);
        let (x, y) = compute_quick_popup_position(
            RectI32::new(16, 980, 32, 32),
            (32, 996),
            popup,
            work_left,
            bounds,
            margin,
        );
        assert_eq!(x, 64 + margin);
        assert!(y >= work_left.y && y + 410 <= work_left.bottom());

        // 4. Right taskbar
        let work_right = RectI32::new(0, 0, 1856, 1080);
        let (x, y) = compute_quick_popup_position(
            RectI32::new(1872, 980, 32, 32),
            (1888, 996),
            popup,
            work_right,
            bounds,
            margin,
        );
        assert_eq!(x, 1856 - 344 - margin);
        assert!(y >= work_right.y && y + 410 <= work_right.bottom());

        // 5. Win11 tray overflow flyout (zero-size anchor -> cursor fallback inside work area)
        let (x, y) = compute_quick_popup_position(
            RectI32::new(0, 0, 0, 0),
            (1720, 920),
            popup,
            work_bottom,
            bounds,
            margin,
        );
        assert!(x >= work_bottom.x && x + 344 <= work_bottom.right());
        assert!(y >= work_bottom.y && y + 410 <= work_bottom.bottom());

        // 6. Left-side negative-coordinate secondary monitor (150% DPI)
        let neg_bounds = RectI32::new(-2880, 0, 2880, 1620);
        let neg_work = RectI32::new(-2880, 0, 2880, 1560);
        let (x, y) = compute_quick_popup_position(
            RectI32::new(-120, 1568, 48, 48),
            (-96, 1592),
            (516, 615),
            neg_work,
            neg_bounds,
            12,
        );
        assert!(x >= neg_work.x && x + 516 <= neg_work.right());
        assert!(y >= neg_work.y && y + 615 <= neg_work.bottom());
    }
}
