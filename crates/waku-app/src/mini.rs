//! The small window that stays on top of other programs while a video plays: the same window, made small, without
//! its frame. Dragged by the picture, resized by its edges.

use crate::app::WakuApp;
use egui::{CursorIcon, Rect, ResizeDirection, Vec2, ViewportCommand as Cmd, WindowLevel, vec2};

const SIZE: Vec2 = vec2(480.0, 270.0);
const MIN: Vec2 = vec2(320.0, 180.0);
/// the window's usual smallest size
pub const NORMAL_MIN: Vec2 = vec2(900.0, 600.0);

/// The window as it was before.
pub struct Before {
    outer: Option<Rect>,
    size: Vec2,
    maximized: bool,
}

/// Which edge or corner of the window the pointer is at.
fn edge(r: Rect, p: egui::Pos2) -> Option<ResizeDirection> {
    use ResizeDirection::*;
    const NEAR: f32 = 7.0;
    let (w, e, n, s) = (p.x - r.left() < NEAR, r.right() - p.x < NEAR, p.y - r.top() < NEAR, r.bottom() - p.y < NEAR);
    Some(match (n, s, w, e) {
        (true, _, true, _) => NorthWest,
        (true, _, _, true) => NorthEast,
        (_, true, true, _) => SouthWest,
        (_, true, _, true) => SouthEast,
        (true, ..) => North,
        (_, true, ..) => South,
        (_, _, true, _) => West,
        (_, _, _, true) => East,
        _ => return None,
    })
}

fn cursor(d: ResizeDirection) -> CursorIcon {
    use ResizeDirection::*;
    match d {
        North | South => CursorIcon::ResizeVertical,
        East | West => CursorIcon::ResizeHorizontal,
        NorthWest | SouthEast => CursorIcon::ResizeNwSe,
        NorthEast | SouthWest => CursorIcon::ResizeNeSw,
    }
}

impl WakuApp {
    fn mini_open(&mut self) {
        let ctx = self.ctx.clone();
        let v = ctx.input(|i| i.viewport().clone());
        let size = v.inner_rect.map_or(vec2(1360.0, 860.0), |r| r.size());
        let maximized = v.maximized == Some(true);
        // into the corner the window ends at: of the screen when it fills it, and always the screen it is on
        if maximized {
            ctx.send_viewport_cmd(Cmd::Maximized(false));
        }
        ctx.send_viewport_cmd(Cmd::MinInnerSize(MIN));
        ctx.send_viewport_cmd(Cmd::Decorations(false));
        ctx.send_viewport_cmd(Cmd::InnerSize(SIZE));
        if let Some(r) = v.outer_rect {
            ctx.send_viewport_cmd(Cmd::OuterPosition(r.max - SIZE - Vec2::splat(20.0)));
        }
        ctx.send_viewport_cmd(Cmd::WindowLevel(WindowLevel::AlwaysOnTop));
        self.mini = Some(Before { outer: v.outer_rect, size, maximized });
    }

    fn mini_close(&mut self) {
        let Some(b) = self.mini.take() else { return };
        let ctx = &self.ctx;
        ctx.send_viewport_cmd(Cmd::WindowLevel(WindowLevel::Normal));
        ctx.send_viewport_cmd(Cmd::Decorations(true));
        // moved first: a window maximizes on the screen most of it is on
        if let Some(r) = b.outer {
            ctx.send_viewport_cmd(Cmd::OuterPosition(if b.maximized { r.min + Vec2::splat(60.0) } else { r.min }));
        }
        ctx.send_viewport_cmd(Cmd::InnerSize(if b.maximized { vec2(1360.0, 860.0) } else { b.size }));
        if b.maximized {
            ctx.send_viewport_cmd(Cmd::Maximized(true));
        }
        ctx.send_viewport_cmd(Cmd::MinInnerSize(NORMAL_MIN));
    }

    /// Every frame, before the player is drawn: the small window's own keys, and the way back once the video is closed.
    pub fn mini_tick(&mut self) {
        if self.mini.is_some() && (self.view.is_none() || self.ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))) {
            self.mini_close();
        }
    }

    /// With the player drawn: its button for the small window, and moving / resizing that window.
    pub fn mini_controls(&mut self, ui: &mut egui::Ui) {
        let Some(v) = self.view.as_mut() else { return };
        if v.view.mini_clicked() {
            if self.mini.is_some() { self.mini_close() } else { self.mini_open() }
        }
        let mini = self.mini.is_some();
        if let Some(v) = &mut self.view {
            v.view.set_mini(Some(mini));
        }
        if !mini {
            return;
        }
        let (full, ctx) = (ui.max_rect(), ui.ctx().clone());
        // at an edge the window resizes, on the picture it moves
        if let Some(d) = ctx.input(|i| i.pointer.latest_pos()).and_then(|p| edge(full, p)) {
            ctx.set_cursor_icon(cursor(d));
            if ctx.input(|i| i.pointer.primary_pressed()) {
                ctx.send_viewport_cmd(Cmd::BeginResize(d));
            }
        } else if !self.mini_moving && ctx.input(|i| i.pointer.primary_down() && i.pointer.is_decidedly_dragging() && i.pointer.press_origin().is_some_and(|p| p.y < full.bottom() - 90.0)) {
            self.mini_moving = true;
            ctx.send_viewport_cmd(Cmd::StartDrag);
        }
        if ctx.input(|i| !i.pointer.primary_down()) {
            self.mini_moving = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::pos2;

    #[test]
    fn edges() {
        let r = Rect::from_min_size(pos2(0.0, 0.0), SIZE);
        assert_eq!(edge(r, pos2(2.0, 2.0)), Some(ResizeDirection::NorthWest));
        assert_eq!(edge(r, pos2(478.0, 268.0)), Some(ResizeDirection::SouthEast));
        assert_eq!(edge(r, pos2(200.0, 268.0)), Some(ResizeDirection::South));
        assert_eq!(edge(r, pos2(200.0, 100.0)), None);
    }
}
