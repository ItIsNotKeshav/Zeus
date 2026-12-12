//! Control-click as a right click, as every Mac app takes it.
//!
//! On macOS, holding Control while clicking opens the context menu: it is
//! how a one-button mouse or a trackpad without "secondary click" turned on
//! right-clicks. winit reports that click as a plain left click with Control
//! held, and egui opens a context menu only on the secondary button, so
//! without this the composer's spelling menu (and every other context menu)
//! could not be reached that way. The window calls [`ControlClick::apply`]
//! on macOS only; elsewhere Ctrl-click keeps its own meanings.

use egui::{Event, PointerButton, RawInput};

/// Turns a Control-held primary click into a secondary one, press and
/// release alike, so a click whose Control is let go before the button
/// still ends as the button it began as.
#[derive(Debug, Default)]
pub struct ControlClick {
    /// Whether the primary button went down with Control and was sent on
    /// as the secondary button, so its release must be too.
    held: bool,
}

impl ControlClick {
    /// Rewrites this frame's pointer events in place.
    pub fn apply(&mut self, input: &mut RawInput) {
        for event in &mut input.events {
            let Event::PointerButton {
                button,
                pressed,
                modifiers,
                ..
            } = event
            else {
                continue;
            };
            if *button != PointerButton::Primary {
                continue;
            }
            let remap = if *pressed {
                // Command-click keeps its own meaning (selecting messages).
                self.held = modifiers.ctrl && !modifiers.mac_cmd && !modifiers.command;
                self.held
            } else {
                std::mem::take(&mut self.held)
            };
            if !remap {
                continue;
            }
            *button = PointerButton::Secondary;
            // The Control was spent on making it a right click: a widget
            // must not also read it as a Ctrl-click.
            modifiers.ctrl = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Modifiers, pos2};

    fn click(button: PointerButton, pressed: bool, modifiers: Modifiers) -> Event {
        Event::PointerButton {
            pos: pos2(10.0, 10.0),
            button,
            pressed,
            modifiers,
        }
    }

    fn buttons(input: &RawInput) -> Vec<(PointerButton, bool, bool)> {
        input
            .events
            .iter()
            .filter_map(|event| match event {
                Event::PointerButton {
                    button,
                    pressed,
                    modifiers,
                    ..
                } => Some((*button, *pressed, modifiers.ctrl)),
                _ => None,
            })
            .collect()
    }

    fn frame(events: Vec<Event>) -> RawInput {
        RawInput {
            events,
            ..RawInput::default()
        }
    }

    const CONTROL: Modifiers = Modifiers {
        ctrl: true,
        ..Modifiers::NONE
    };

    #[test]
    fn a_control_click_becomes_a_right_click() {
        let mut remap = ControlClick::default();
        let mut input = frame(vec![
            click(PointerButton::Primary, true, CONTROL),
            click(PointerButton::Primary, false, CONTROL),
        ]);
        remap.apply(&mut input);
        assert_eq!(
            buttons(&input),
            [
                (PointerButton::Secondary, true, false),
                (PointerButton::Secondary, false, false)
            ]
        );
    }

    /// Control let go before the button, across frames: the release still
    /// ends the right click it began, so egui sees a whole click.
    #[test]
    fn the_release_follows_the_press_even_without_control() {
        let mut remap = ControlClick::default();
        let mut down = frame(vec![click(PointerButton::Primary, true, CONTROL)]);
        remap.apply(&mut down);
        let mut up = frame(vec![click(PointerButton::Primary, false, Modifiers::NONE)]);
        remap.apply(&mut up);
        assert_eq!(buttons(&up), [(PointerButton::Secondary, false, false)]);
        // The next plain click is left alone.
        let mut next = frame(vec![
            click(PointerButton::Primary, true, Modifiers::NONE),
            click(PointerButton::Primary, false, CONTROL),
        ]);
        remap.apply(&mut next);
        assert_eq!(
            buttons(&next),
            [
                (PointerButton::Primary, true, false),
                (PointerButton::Primary, false, true)
            ]
        );
    }

    #[test]
    fn plain_command_and_real_right_clicks_are_left_alone() {
        let mut remap = ControlClick::default();
        let command = Modifiers {
            mac_cmd: true,
            command: true,
            ctrl: true,
            ..Modifiers::NONE
        };
        let events = vec![
            click(PointerButton::Primary, true, Modifiers::NONE),
            click(PointerButton::Primary, false, Modifiers::NONE),
            click(PointerButton::Primary, true, command),
            click(PointerButton::Primary, false, command),
            click(PointerButton::Secondary, true, CONTROL),
            click(PointerButton::Secondary, false, CONTROL),
        ];
        let mut input = frame(events);
        let before = buttons(&input);
        remap.apply(&mut input);
        assert_eq!(buttons(&input), before);
    }

    /// Whether a Control-click on a widget opens its context menu, with the
    /// clicks sent through [`ControlClick`] or not.
    fn control_click_opens_menu(remapped: bool) -> bool {
        let ctx = egui::Context::default();
        let mut remap = ControlClick::default();
        let mut opened = false;
        let at = pos2(40.0, 20.0);
        let frames = [
            vec![Event::PointerMoved(at)],
            vec![click(PointerButton::Primary, true, CONTROL)],
            vec![click(PointerButton::Primary, false, CONTROL)],
            vec![],
        ];
        for events in frames {
            let mut input = RawInput {
                events,
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(400.0, 200.0),
                )),
                ..RawInput::default()
            };
            if remapped {
                remap.apply(&mut input);
            }
            let mut output = ctx.run_ui(input, |ui| {
                let response = ui.allocate_rect(
                    egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(200.0, 100.0)),
                    egui::Sense::click(),
                );
                response.context_menu(|ui| {
                    opened = true;
                    ui.allocate_space(egui::vec2(10.0, 10.0));
                });
            });
            output.textures_delta.clear();
        }
        opened
    }

    /// The whole point: egui opens a context menu (such as the composer's
    /// spelling menu) only on a secondary click, so a bare Control-click
    /// never reached it, and through [`ControlClick`] it does.
    #[test]
    fn a_control_click_opens_a_context_menu() {
        assert!(!control_click_opens_menu(false));
        assert!(control_click_opens_menu(true));
    }
}
