use crate::domain::region::LogicalRect;

#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct DisplayGeometry {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub scale: f64,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct DisplayDescriptor {
    pub id: String,
    pub index: usize,
    pub virtual_rect: LogicalRect,
    pub pixel_width: u32,
    pub pixel_height: u32,
    pub scale: f64,
    pub css_per_virtual: f64,
    pub pixels_per_virtual: f64,
    pub is_primary: bool,
}

impl DisplayDescriptor {
    pub fn to_display_geometry(&self) -> DisplayGeometry {
        DisplayGeometry {
            x: (self.virtual_rect.left * self.pixels_per_virtual).round() as i32,
            y: (self.virtual_rect.top * self.pixels_per_virtual).round() as i32,
            width: self.pixel_width,
            height: self.pixel_height,
            scale: self.scale,
        }
    }

    pub fn contains_rect(&self, rect: LogicalRect, eps: f64) -> bool {
        rect.left >= self.virtual_rect.left - eps
            && rect.top >= self.virtual_rect.top - eps
            && rect.right() <= self.virtual_rect.right() + eps
            && rect.bottom() <= self.virtual_rect.bottom() + eps
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct VirtualDesktop {
    pub displays: Vec<DisplayDescriptor>,
}

impl VirtualDesktop {
    pub fn new(displays: Vec<DisplayDescriptor>) -> Self {
        Self { displays }
    }

    pub fn bounding_rect(&self) -> Option<LogicalRect> {
        let mut iter = self.displays.iter();
        let first = iter.next()?.virtual_rect;
        let mut left = first.left;
        let mut top = first.top;
        let mut right = first.right();
        let mut bottom = first.bottom();
        for d in iter {
            left = left.min(d.virtual_rect.left);
            top = top.min(d.virtual_rect.top);
            right = right.max(d.virtual_rect.right());
            bottom = bottom.max(d.virtual_rect.bottom());
        }
        Some(LogicalRect {
            left,
            top,
            width: (right - left).max(0.0),
            height: (bottom - top).max(0.0),
        })
    }

    pub fn display_containing_point(&self, x: f64, y: f64) -> Option<&DisplayDescriptor> {
        self.displays
            .iter()
            .find(|d| d.virtual_rect.contains_point(x, y))
    }

    pub fn intersected_displays(&self, rect: LogicalRect) -> Vec<&DisplayDescriptor> {
        self.displays
            .iter()
            .filter(|d| rect.intersect(d.virtual_rect).is_some())
            .collect()
    }

    pub fn largest_overlap_display(&self, rect: LogicalRect) -> Option<&DisplayDescriptor> {
        self.displays
            .iter()
            .filter_map(|d| rect.intersect(d.virtual_rect).map(|inter| (d, inter.area())))
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(d, _)| d)
    }

    pub fn output_pixels_per_virtual(&self, rect: LogicalRect) -> Option<f64> {
        self.intersected_displays(rect)
            .into_iter()
            .map(|d| d.pixels_per_virtual)
            .reduce(f64::max)
    }

    pub fn resolve_anchor_display(
        &self,
        anchor_id: Option<&str>,
        rect: LogicalRect,
        fallback_index: usize,
    ) -> Option<&DisplayDescriptor> {
        if let Some(id) = anchor_id {
            if let Some(found) = self.displays.iter().find(|d| d.id == id) {
                return Some(found);
            }
        }
        self.largest_overlap_display(rect)
            .or_else(|| self.displays.get(fallback_index))
            .or_else(|| self.displays.first())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mac_display(id: &str, index: usize, x: f64, y: f64, w: f64, h: f64, scale: f64) -> DisplayDescriptor {
        DisplayDescriptor {
            id: id.to_string(),
            index,
            virtual_rect: LogicalRect {
                left: x,
                top: y,
                width: w,
                height: h,
            },
            pixel_width: (w * scale).round() as u32,
            pixel_height: (h * scale).round() as u32,
            scale,
            css_per_virtual: 1.0,
            pixels_per_virtual: scale,
            is_primary: index == 0,
        }
    }

    #[test]
    fn bounding_rect_spans_negative_and_offset_displays() {
        let desktop = VirtualDesktop::new(vec![
            mac_display("main", 0, 0.0, 0.0, 1512.0, 982.0, 2.0),
            mac_display("left", 1, -1920.0, -98.0, 1920.0, 1080.0, 1.0),
        ]);
        assert_eq!(
            desktop.bounding_rect(),
            Some(LogicalRect {
                left: -1920.0,
                top: -98.0,
                width: 3432.0,
                height: 1080.0,
            })
        );
        assert_eq!(desktop.display_containing_point(-100.0, 500.0).map(|d| d.index), Some(1));
        assert_eq!(desktop.display_containing_point(500.0, 500.0).map(|d| d.index), Some(0));
        // Dead zone above main monitor
        assert!(desktop.display_containing_point(500.0, -50.0).is_none());
    }

    #[test]
    fn mixed_dpi_output_ppv_picks_highest_intersected_scale() {
        let desktop = VirtualDesktop::new(vec![
            mac_display("retina", 0, 0.0, 0.0, 1512.0, 982.0, 2.0),
            mac_display("ext", 1, 1512.0, 0.0, 1920.0, 1080.0, 1.0),
        ]);
        // Completely inside external 1x display -> 1.0
        let on_ext = LogicalRect {
            left: 1600.0,
            top: 100.0,
            width: 300.0,
            height: 200.0,
        };
        assert_eq!(desktop.output_pixels_per_virtual(on_ext), Some(1.0));

        // Spanning retina (2x) and external (1x) -> 2.0
        let spanning = LogicalRect {
            left: 1400.0,
            top: 100.0,
            width: 400.0,
            height: 200.0,
        };
        assert_eq!(desktop.output_pixels_per_virtual(spanning), Some(2.0));
        assert_eq!(
            desktop.largest_overlap_display(spanning).map(|d| d.id.as_str()),
            Some("ext")
        );
    }

    #[test]
    fn resolve_anchor_prefers_id_then_largest_overlap() {
        let desktop = VirtualDesktop::new(vec![
            mac_display("left", 0, 0.0, 0.0, 1000.0, 800.0, 2.0),
            mac_display("right", 1, 1000.0, 0.0, 1000.0, 800.0, 1.0),
        ]);
        let rect = LogicalRect {
            left: 900.0,
            top: 100.0,
            width: 500.0,
            height: 200.0,
        };
        assert_eq!(
            desktop.resolve_anchor_display(Some("left"), rect, 0).map(|d| d.id.as_str()),
            Some("left")
        );
        assert_eq!(
            desktop.resolve_anchor_display(Some("missing"), rect, 0).map(|d| d.id.as_str()),
            Some("right")
        );
    }
}
