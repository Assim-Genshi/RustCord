//! Custom layout: sections dragged around the window dock to a side with a
//! snap preview (`#583`).
//!
//! The model here is pure geometry and saved choices; the drawing sits in
//! `ui::mod` (`chat_side_panel`, `layout_drag_ui`) and Settings → Appearance
//! has the same choices as radio rows plus "Reset Layout". Only the member
//! list docks for now; `Section` and `Dock` leave room for the channel list,
//! the voice panel and top/bottom docks.

use eframe::egui::{
    self, pos2, vec2, Color32, Context, Id, Pos2, Rect, Response, Sense, Stroke, Ui,
};

/// The narrowest the chat may get beside a docked member list, in points
/// (Discord's own smallest channel view).
pub const MIN_CHAT_WIDTH: f32 = 315.0;

/// The share of the region along each edge where a panel snaps.
const SIDE_BAND: f32 = 0.25;
const VERTICAL_BAND: f32 = 0.20;

/// Blue outline of the drop preview.
const PREVIEW_BLUE: Color32 = Color32::from_rgb(0x58, 0x65, 0xf2);
const PREVIEW_FILL: Color32 = Color32::from_rgba_premultiplied(0x16, 0x19, 0x3c, 0x30);

/// A part of the window that can be moved.
// (The other sections are named now so the saved layout and snap checks have
// their place when their drag handles land.)
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Section {
    ChannelList,
    Chat,
    MemberList,
    VoicePanel,
}

/// Where a dragged section lands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Dock {
    Left,
    Right,
    Top,
    Bottom,
}

/// The saved custom layout. Defaults match Discord's own.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Layout {
    pub member_list: Dock,
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            member_list: Dock::Right,
        }
    }
}

impl Layout {
    /// The saved choices with anything unsupported put back to its default
    /// (a hand-edited `prefs.json` can say `"top"` for the member list).
    pub fn sanitized(&self) -> Self {
        Self {
            member_list: if can_dock(Section::MemberList, self.member_list) {
                self.member_list
            } else {
                Dock::Right
            },
        }
    }

    /// Puts `section` on `dock`. False when that dock isn't allowed or is
    /// already where it is.
    pub fn set_dock(&mut self, section: Section, dock: Dock) -> bool {
        let slot = match section {
            Section::MemberList if can_dock(section, dock) => &mut self.member_list,
            _ => return false,
        };
        if *slot == dock {
            return false;
        }
        *slot = dock;
        true
    }

    /// Goes back to the default layout. False when it already was the default.
    pub fn reset(&mut self) -> bool {
        let default = Self::default();
        if *self == default {
            return false;
        }
        *self = default;
        true
    }
}

/// Whether `section` may sit on `dock`.
pub fn can_dock(section: Section, dock: Dock) -> bool {
    matches!(
        (section, dock),
        (Section::MemberList, Dock::Left | Dock::Right)
    )
}

/// Whether `section` can be dragged at all yet.
pub fn accepts(section: Section) -> bool {
    matches!(section, Section::MemberList)
}

/// Where a drop would land, and the outline drawn while dragging.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DropTarget {
    pub dock: Dock,
    pub rect: Rect,
}

/// The dock zone under `pointer`, before checking whether the section may
/// use it: the outer band of `region` along its nearest side, or None in the
/// middle (so there is no outline there and the drop is cancelled).
pub fn zone(pointer: Pos2, region: Rect) -> Option<Dock> {
    if region.width() <= 0.0 || region.height() <= 0.0 || !region.contains(pointer) {
        return None;
    }
    let fx = (pointer.x - region.left()) / region.width();
    let fy = (pointer.y - region.top()) / region.height();
    if fx <= SIDE_BAND {
        Some(Dock::Left)
    } else if fx >= 1.0 - SIDE_BAND {
        Some(Dock::Right)
    } else if fy <= VERTICAL_BAND {
        Some(Dock::Top)
    } else if fy >= 1.0 - VERTICAL_BAND {
        Some(Dock::Bottom)
    } else {
        None
    }
}

/// The rectangle a `width`-wide panel covers on `dock`, or None when the
/// dock isn't supported or the chat would be left narrower than
/// [`MIN_CHAT_WIDTH`].
pub fn dock_rect(region: Rect, dock: Dock, width: f32) -> Option<Rect> {
    let width = width.max(0.0);
    if region.width() - width < MIN_CHAT_WIDTH || region.height() <= 0.0 {
        return None;
    }
    match dock {
        Dock::Left => Some(Rect::from_min_max(
            region.min,
            pos2(region.left() + width, region.bottom()),
        )),
        Dock::Right => Some(Rect::from_min_max(
            pos2(region.right() - width, region.top()),
            region.max,
        )),
        Dock::Top | Dock::Bottom => None,
    }
}

/// The preview target while `section` is dragged over `region`, if the
/// pointer is in a slot that section may take and minimum sizes are met.
pub fn snap(section: Section, pointer: Pos2, region: Rect, width: f32) -> Option<DropTarget> {
    if !accepts(section) {
        return None;
    }
    let dock = zone(pointer, region)?;
    if !can_dock(section, dock) {
        return None;
    }
    let rect = dock_rect(region, dock, width)?;
    Some(DropTarget { dock, rect })
}

fn drag_id() -> Id {
    Id::new("layout_drag_section")
}

fn region_id() -> Id {
    Id::new("layout_drag_region")
}

fn grip_id() -> Id {
    Id::new("layout_grip_present")
}

/// Clears the per-frame bits (region and grip presence) at the top of the
/// main UI; a drag in progress carries over in its own temp value.
pub fn begin_frame(ctx: &Context) {
    ctx.data_mut(|d| {
        d.insert_temp(region_id(), None::<Rect>);
        d.insert_temp(grip_id(), false);
    });
}

/// The chat region a snap is measured against this frame (below its header).
pub fn set_region(ctx: &Context, rect: Rect) {
    ctx.data_mut(|d| d.insert_temp(region_id(), rect));
}

pub fn region(ctx: &Context) -> Option<Rect> {
    ctx.data(|d| d.get_temp::<Rect>(region_id()))
}

/// Marks that the dragged section's grip was drawn this frame (if it isn't,
/// the section went away mid-drag and the drag is cancelled).
pub fn mark_grip(ctx: &Context) {
    ctx.data_mut(|d| d.insert_temp(grip_id(), true));
}

pub fn grip_present(ctx: &Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(grip_id())).unwrap_or(false)
}

pub fn start_drag(ctx: &Context, section: Section) {
    ctx.data_mut(|d| d.insert_temp(drag_id(), Some(section)));
}

pub fn active_drag(ctx: &Context) -> Option<Section> {
    ctx.data(|d| d.get_temp::<Option<Section>>(drag_id()))
        .flatten()
}

pub fn end_drag(ctx: &Context) {
    ctx.data_mut(|d| d.insert_temp(drag_id(), None::<Section>));
}

/// A small grip in the panel's top-right corner. Dragging it starts moving
/// `section`; the edge places it in the panel's own coordinates.
pub fn grip(ui: &mut Ui, section: Section, hover: Color32, ink: Color32) -> Response {
    let panel = ui.max_rect();
    let rect = Rect::from_min_size(
        pos2(panel.right() - 26.0, panel.top() + 6.0),
        vec2(20.0, 20.0),
    );
    let resp = ui.interact(rect, Id::new(("layout_grip", section as u8)), Sense::drag());
    let resp = resp.on_hover_cursor(egui::CursorIcon::Grab);
    if resp.hovered() || resp.dragged() {
        ui.painter().rect_filled(rect, 4.0, hover);
    }
    let c = if resp.hovered() || resp.dragged() {
        ink
    } else {
        Color32::from_gray(142)
    };
    for (ix, iy) in [(0, 0), (0, 1), (0, 2), (1, 0), (1, 1), (1, 2)] {
        let p = pos2(
            rect.center().x + (ix as f32 - 0.5) * 5.0,
            rect.center().y + (iy as f32 - 1.0) * 5.0,
        );
        ui.painter().circle_filled(p, 1.4, c);
    }
    if resp.drag_started() || resp.dragged() {
        start_drag(ui.ctx(), section);
    }
    resp
}

/// Paints the blue outline showing where the dragged section will land.
pub fn paint_preview(ctx: &Context, rect: Rect) {
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Tooltip,
        Id::new("layout_drag_preview"),
    ));
    painter.rect_filled(rect, 0.0, PREVIEW_FILL);
    painter.rect_stroke(rect.shrink(1.0), 0.0, Stroke::new(2.0_f32, PREVIEW_BLUE));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn region() -> Rect {
        Rect::from_min_size(pos2(0.0, 48.0), vec2(1000.0, 760.0))
    }

    fn width() -> f32 {
        264.0
    }

    #[test]
    fn default_layout_is_discord_layout() {
        let layout = Layout::default();
        assert_eq!(layout.member_list, Dock::Right);
        assert_eq!(layout, layout.sanitized());
        assert!(!layout.clone().reset());
    }

    #[test]
    fn left_edge_previews_the_left_dock() {
        let r = region();
        let target =
            snap(Section::MemberList, pos2(20.0, 400.0), r, width()).expect("left edge snaps");
        assert_eq!(target.dock, Dock::Left);
        assert_eq!(target.rect.left(), r.left());
        assert_eq!(target.rect.right(), r.left() + width());
        assert_eq!(target.rect.top(), r.top());
        assert_eq!(target.rect.bottom(), r.bottom());
    }

    #[test]
    fn right_edge_previews_the_right_dock() {
        let r = region();
        let target =
            snap(Section::MemberList, pos2(980.0, 400.0), r, width()).expect("right edge snaps");
        assert_eq!(target.dock, Dock::Right);
        assert_eq!(target.rect.left(), r.right() - width());
        assert_eq!(target.rect.right(), r.right());
        assert_eq!(target.rect.top(), r.top());
        assert_eq!(target.rect.bottom(), r.bottom());
    }

    #[test]
    fn corners_belong_to_a_side() {
        let r = region();
        assert_eq!(
            snap(Section::MemberList, pos2(10.0, 60.0), r, width()).map(|t| t.dock),
            Some(Dock::Left)
        );
        assert_eq!(
            snap(Section::MemberList, pos2(990.0, 60.0), r, width()).map(|t| t.dock),
            Some(Dock::Right)
        );
    }

    #[test]
    fn top_bottom_and_middle_do_not_snap_for_the_member_list() {
        let r = region();
        assert_eq!(
            snap(Section::MemberList, pos2(500.0, r.top() + 10.0), r, width()),
            None
        );
        assert_eq!(
            snap(
                Section::MemberList,
                pos2(500.0, r.bottom() - 10.0),
                r,
                width()
            ),
            None
        );
        assert_eq!(snap(Section::MemberList, r.center(), r, width()), None);
    }

    #[test]
    fn outside_the_region_does_not_snap() {
        let r = region();
        assert_eq!(
            snap(Section::MemberList, pos2(-5.0, 400.0), r, width()),
            None
        );
        assert_eq!(
            snap(
                Section::MemberList,
                pos2(500.0, r.bottom() + 5.0),
                r,
                width()
            ),
            None
        );
    }

    #[test]
    fn narrow_windows_respect_the_minimum_chat_width() {
        let r = Rect::from_min_size(Pos2::ZERO, vec2(width() + MIN_CHAT_WIDTH - 1.0, 600.0));
        assert_eq!(
            snap(Section::MemberList, pos2(10.0, 300.0), r, width()),
            None
        );
        let exact = Rect::from_min_size(Pos2::ZERO, vec2(width() + MIN_CHAT_WIDTH, 600.0));
        assert!(snap(Section::MemberList, pos2(10.0, 300.0), exact, width()).is_some());
    }

    #[test]
    fn sections_that_cannot_move_yet_never_snap() {
        let r = region();
        for section in [Section::ChannelList, Section::Chat, Section::VoicePanel] {
            assert!(!accepts(section));
            assert_eq!(snap(section, pos2(10.0, 400.0), r, width()), None);
        }
    }

    #[test]
    fn set_dock_only_accepts_supported_slots() {
        let mut layout = Layout::default();
        assert!(!layout.set_dock(Section::MemberList, Dock::Top));
        assert!(!layout.set_dock(Section::MemberList, Dock::Bottom));
        assert!(!layout.set_dock(Section::Chat, Dock::Left));
        assert!(
            !layout.set_dock(Section::MemberList, Dock::Right),
            "already there"
        );
        assert_eq!(layout, Layout::default());
        assert!(layout.set_dock(Section::MemberList, Dock::Left));
        assert_eq!(layout.member_list, Dock::Left);
        assert!(
            !layout.set_dock(Section::MemberList, Dock::Left),
            "already there"
        );
        assert!(layout.reset());
        assert_eq!(layout, Layout::default());
    }

    #[test]
    fn unsaved_slots_are_sanitized_on_read() {
        let odd = Layout {
            member_list: Dock::Top,
        };
        assert_eq!(odd.sanitized().member_list, Dock::Right);
        let left = Layout {
            member_list: Dock::Left,
        };
        assert_eq!(left.sanitized(), left);
    }

    #[test]
    fn layout_round_trips_through_json() {
        let mut layout = Layout::default();
        assert!(layout.set_dock(Section::MemberList, Dock::Left));
        let json = serde_json::to_string(&layout).unwrap();
        assert!(json.contains("left"), "{json}");
        let back: Layout = serde_json::from_str(&json).unwrap();
        assert_eq!(back, layout);
        // A missing field (the old prefs.json) takes the default.
        let old: Layout = serde_json::from_str("{}").unwrap();
        assert_eq!(old, Layout::default());
    }
}
