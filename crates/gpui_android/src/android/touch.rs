use std::collections::HashMap;

use gpui::{PlatformInput, TouchEvent, TouchId, TouchPhase, point, px};

pub const ACTION_DOWN: u32 = 0;
pub const ACTION_UP: u32 = 1;
pub const ACTION_MOVE: u32 = 2;
pub const ACTION_CANCEL: u32 = 3;
pub const ACTION_POINTER_DOWN: u32 = 5;
pub const ACTION_POINTER_UP: u32 = 6;

#[derive(Clone, Copy, Debug)]
pub struct AndroidPointer {
    pub id: i32,
    pub x: f32,
    pub y: f32,
}

#[derive(Clone, Copy, Debug)]
struct ActiveTouch {
    id: TouchId,
    x: f32,
    y: f32,
}

/// Tracks Android pointer IDs and assigns GPUI IDs that are never reused.
#[derive(Default)]
pub struct AndroidTouchTracker {
    active: HashMap<i32, ActiveTouch>,
    next_id: u64,
}

impl AndroidTouchTracker {
    pub fn process(
        &mut self,
        action: u32,
        action_index: usize,
        pointers: &[AndroidPointer],
        scale_factor: f32,
    ) -> Vec<PlatformInput> {
        let scale = if scale_factor.is_finite() && scale_factor > 0.0 {
            scale_factor
        } else {
            1.0
        };

        let mut events = Vec::new();

        match action {
            ACTION_DOWN | ACTION_POINTER_DOWN => {
                let Some(pointer) = pointers.get(action_index) else {
                    return events;
                };

                // Defensive cleanup if Android unexpectedly reuses an active ID.
                self.active.remove(&pointer.id);

                let id = TouchId(self.next_id);
                self.next_id = self.next_id.wrapping_add(1);

                self.active.insert(
                    pointer.id,
                    ActiveTouch {
                        id,
                        x: pointer.x,
                        y: pointer.y,
                    },
                );

                events.push(Self::event(
                    id,
                    TouchPhase::Started,
                    pointer.x,
                    pointer.y,
                    scale,
                ));
            }

            ACTION_MOVE => {
                for pointer in pointers {
                    if let Some(touch) = self.active.get_mut(&pointer.id) {
                        touch.x = pointer.x;
                        touch.y = pointer.y;

                        events.push(Self::event(
                            touch.id,
                            TouchPhase::Moved,
                            pointer.x,
                            pointer.y,
                            scale,
                        ));
                    }
                }
            }

            ACTION_UP | ACTION_POINTER_UP => {
                let Some(pointer) = pointers.get(action_index) else {
                    return events;
                };

                if let Some(touch) = self.active.remove(&pointer.id) {
                    events.push(Self::event(
                        touch.id,
                        TouchPhase::Ended,
                        pointer.x,
                        pointer.y,
                        scale,
                    ));
                }
            }

            ACTION_CANCEL => {
                for pointer in pointers {
                    if let Some(touch) = self.active.get_mut(&pointer.id) {
                        touch.x = pointer.x;
                        touch.y = pointer.y;
                    }
                }

                for (_, touch) in self.active.drain() {
                    events.push(Self::event(
                        touch.id,
                        TouchPhase::Cancelled,
                        touch.x,
                        touch.y,
                        scale,
                    ));
                }
            }

            _ => {}
        }

        events
    }

    fn event(id: TouchId, phase: TouchPhase, x: f32, y: f32, scale: f32) -> PlatformInput {
        PlatformInput::Touch(TouchEvent {
            id,
            phase,
            position: point(px(x / scale), px(y / scale)),
            predicted_position: None,
            force: None,
        })
    }

    pub fn active_count(&self) -> usize {
        self.active.len()
    }
}
