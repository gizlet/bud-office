//! The Gizlet buttons from gizlet-device-input: the keyboard, the
//! controllers and, on Gizlet OS, the handheld's own devices, through the
//! player's mapping (`GIZLET_INPUT_CONFIG`), the defaults and the A/B setting.
//!
//! Default keys: arrows or WASD move; Space, Enter or K is A; Backspace or J
//! is B; I is X; U is Y; Q and E are L1 and R1; P is Start; O is Select.

use gizlet_device_input::{self as device, Frame, BUTTONS};

pub use gizlet_device_input::Button;

const DIRS: [Button; 4] = [Button::Up, Button::Down, Button::Left, Button::Right];

/// The left stick also steers menus past this far, and never inside its dead zone.
const STEER: f32 = 0.6;

/// Menu auto-repeat for one direction: how long it has now been held, and
/// whether it repeats this frame. It repeats only while still held, first
/// after 0.38 s and then every 0.11 s.
fn repeat(held: f32, down: bool, dt: f32) -> (f32, bool) {
    const FIRST: f32 = 0.38;
    const EVERY: f32 = 0.11;
    if !down {
        return (0.0, false);
    }
    let now = held + dt;
    let fires = held >= FIRST && ((held - FIRST) / EVERY).floor() != ((now - FIRST) / EVERY).floor();
    (now, fires)
}

pub struct Controls {
    input: device::Input,
    cur: [bool; BUTTONS],
    prev: [bool; BUTTONS],
    /// Pressed since the previous poll (including quick taps released before it).
    taps: [bool; BUTTONS],
    /// Seconds each direction has been held, for menu auto-repeat.
    held: [f32; 4],
    repeat: [bool; 4],
}

impl Controls {
    pub fn new() -> Controls {
        Controls::from_input(device::Input::default())
    }

    fn from_input(input: device::Input) -> Controls {
        Controls {
            input,
            cur: [false; BUTTONS],
            prev: [false; BUTTONS],
            taps: [false; BUTTONS],
            held: [0.0; 4],
            repeat: [false; 4],
        }
    }

    pub fn poll(&mut self, dt: f32, time: f64) {
        let frame = self.input.read(time, false);
        self.update(&frame, dt);
    }

    fn update(&mut self, frame: &Frame, dt: f32) {
        let mut buttons = frame.mapped.buttons;
        let steer = STEER.max(self.input.config.deadzone[0]);
        let (x, y) = frame.mapped.raw[0];
        for (b, on) in [
            (Button::Up, y < -steer),
            (Button::Down, y > steer),
            (Button::Left, x < -steer),
            (Button::Right, x > steer),
        ] {
            buttons[b as usize] |= on;
        }
        self.prev = self.cur;
        self.cur = buttons;
        self.taps = frame.presses;
        for (i, d) in DIRS.iter().enumerate() {
            let idx = *d as usize;
            if self.taps[idx] {
                self.held[i] = 0.0;
            }
            (self.held[i], self.repeat[i]) = repeat(self.held[i], self.cur[idx], dt);
        }
    }

    /// Pressed since the last poll: newly held, or tapped between two polls.
    pub fn pressed(&self, b: Button) -> bool {
        (self.cur[b as usize] && !self.prev[b as usize]) || self.taps[b as usize]
    }

    /// Pressed, or repeating while held: for menu directions.
    pub fn nav(&self, b: Button) -> bool {
        self.pressed(b) || DIRS.iter().position(|d| *d == b).is_some_and(|i| self.repeat[i])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gizlet_device_input::{InputConfig, Pad, Raw};

    fn frame(config: &InputConfig, keys: &[&str], pad: Option<Pad>) -> Frame {
        let mut raw = Raw::default();
        for k in keys {
            raw.set_key(k);
        }
        raw.pads.extend(pad);
        Frame { mapped: config.resolve(&raw), ..Frame::default() }
    }

    #[test]
    fn default_keys_follow_device_input_and_ignore_reserved_keys() {
        let config = InputConfig::default();
        let mut controls = Controls::from_input(device::Input::new(config.clone()));
        controls.update(&frame(&config, &["KeyP", "KeyQ", "KeyE", "KeyI", "KeyU", "KeyK"], None), 1.0 / 30.0);
        for b in [Button::Start, Button::L1, Button::R1, Button::X, Button::Y, Button::A] {
            assert!(controls.pressed(b), "{b:?} should be pressed");
        }
        let mut controls = Controls::from_input(device::Input::new(config.clone()));
        controls.update(&frame(&config, &["Escape", "Tab"], None), 1.0 / 30.0);
        for b in Button::ALL {
            assert!(!controls.pressed(b), "reserved keys must not press {b:?}");
        }
    }

    #[test]
    fn custom_profile_rebinds_without_default_keys_leaking() {
        let config = InputConfig::parse(
            r#"{"version":1,"keyboard":{"a":["KeyA"],"b":["KeyD"],"left":["ArrowLeft"],"start":["KeyM"]}}"#,
        )
        .unwrap();
        let mut controls = Controls::from_input(device::Input::new(config.clone()));
        controls.update(&frame(&config, &["KeyK", "KeyP"], None), 1.0 / 30.0);
        assert!(!controls.pressed(Button::A) && !controls.pressed(Button::Start));
        controls.update(&frame(&config, &["KeyA", "KeyM"], None), 1.0 / 30.0);
        assert!(controls.pressed(Button::A) && controls.pressed(Button::Start) && !controls.pressed(Button::Left));
    }

    #[test]
    fn swap_ab_delegates_to_device_input_for_controllers_only() {
        let mut config = InputConfig::default();
        config.swap_ab(true);
        let mut controls = Controls::from_input(device::Input::new(config.clone()));
        let mut east = Pad::default();
        east.buttons[device::position_index("east").unwrap()] = true;
        controls.update(&frame(&config, &[], Some(east)), 1.0 / 30.0);
        assert!(controls.pressed(Button::B) && !controls.pressed(Button::A));

        let mut controls = Controls::from_input(device::Input::new(config.clone()));
        controls.update(&frame(&config, &["KeyK"], None), 1.0 / 30.0);
        assert!(controls.pressed(Button::A) && !controls.pressed(Button::B));
    }

    #[test]
    fn left_stick_steers_menus_past_deadzone() {
        let config = InputConfig::parse(r#"{"version":1,"sticks":{"left":{"deadzone":0.75}}}"#).unwrap();
        let mut controls = Controls::from_input(device::Input::new(config.clone()));
        let mut pad = Pad::default();
        pad.axes[1] = 0.65;
        controls.update(&frame(&config, &[], Some(pad)), 1.0 / 30.0);
        assert!(!controls.nav(Button::Down), "stick inside configured deadzone must not steer");
        pad.axes[1] = 0.8;
        controls.update(&frame(&config, &[], Some(pad)), 1.0 / 30.0);
        assert!(controls.nav(Button::Down), "stick past configured deadzone steers");
    }

    #[test]
    fn quick_tap_between_polls_counts_as_pressed_and_restarts_repeat() {
        let mut controls = Controls::from_input(device::Input::new(InputConfig::default()));
        let mut f = Frame::default();
        f.presses[Button::A as usize] = true;
        controls.update(&f, 1.0 / 30.0);
        assert!(controls.pressed(Button::A));
        controls.update(&Frame::default(), 1.0 / 30.0);
        assert!(!controls.pressed(Button::A));

        // Hold Right past the repeat threshold, then simulate a release+repress between frames.
        let mut held = Frame::default();
        held.mapped.buttons[Button::Right as usize] = true;
        for _ in 0..15 {
            controls.update(&held, 1.0 / 30.0);
        }
        let mut retap = held.clone();
        retap.presses[Button::Right as usize] = true;
        controls.update(&retap, 1.0 / 30.0);
        assert!(controls.pressed(Button::Right));
        controls.update(&held, 1.0 / 30.0);
        assert!(!controls.nav(Button::Right), "repeat delay should restart after a fresh press");
    }

    /// Counts repeats over `frames` held frames, then one released frame.
    fn run(frames: usize) -> (usize, bool) {
        let (mut held, mut n) = (0.0, 0);
        for _ in 0..frames {
            let (h, fires) = repeat(held, true, 1.0 / 60.0);
            held = h;
            n += fires as usize;
        }
        (n, repeat(held, false, 1.0 / 60.0).1)
    }

    #[test]
    fn repeats_while_held_only() {
        assert_eq!(run(20).0, 0, "no repeat before 0.38 s");
        let (n, on_release) = run(60);
        assert!((5..=6).contains(&n), "about one repeat per 0.11 s after 0.38 s, got {n}");
        assert!(!on_release, "releasing a held direction must not step the menu");
    }
}
